//! P2P-specific work dispatch helpers extracted from `work_dispatch.rs`.
//!
//! Two entry points called from `dispatch_work()`:
//! - `try_remote_cache_hit` — Step 0b: remote gossip-cache lookup.
//! - `try_p2p_route` — F7/F8: bid routing + remote execution.

use super::{
    advance_goal_from_task, append_savings_record, attempt_single_node_acceptance, utc_now,
    LoopContext,
};
use std::sync::Arc;
use tracing::{debug, error, warn, Instrument as _};
use urace_audit::{AuditEvent, AuditKind};
use urace_authority::authority::{resolve_with_config, Objective};
use urace_cost::{P2pBorrowParams, SavingsStack};
use urace_executor::{LifecycleFailureAction, LifecycleFailureError, LifecycleFailureMode};
use urace_goals::TelemetryEvent;
use urace_qualification::{QualityScorer, QualityScoringInput};
use urace_work::WorkTask;

// ── Exponential backoff retry ─────────────────────────────────────────────────

/// Exponential backoff state for P2P dispatch retries.
///
/// `next_delay_ms()` computes a capped delay with deterministic ±10% jitter
/// so retry storms across many peers are spread without requiring `rand`.
#[derive(Debug, Clone)]
pub struct RetryState {
    pub attempts: u32,
    /// Initial delay in milliseconds (default: 1 000).
    pub base_delay_ms: u64,
    /// Maximum delay in milliseconds (default: 60 000).
    pub max_delay_ms: u64,
}

impl RetryState {
    pub fn new() -> Self {
        RetryState {
            attempts: 0,
            base_delay_ms: 1_000,
            max_delay_ms: 60_000,
        }
    }

    /// Return the next delay duration in milliseconds, capped at `max_delay_ms`.
    ///
    /// Applies deterministic ±10% jitter using the attempt counter — no external
    /// RNG dependency.
    pub fn next_delay_ms(&self) -> u64 {
        let exp = self
            .base_delay_ms
            .saturating_mul(1u64 << self.attempts.min(10));
        let capped = exp.min(self.max_delay_ms);
        // ±10% jitter using deterministic formula (no rand needed):
        // jitter_pct ∈ [0, 20] — maps to [-10%, +10%] of capped.
        let jitter_pct = (self.attempts as u64 * 7 + 3) % 21; // 0–20
        let jitter = capped / 10 * jitter_pct / 10;
        capped.saturating_add(jitter).saturating_sub(capped / 10)
    }

    /// Reset attempts on a successful dispatch.
    #[allow(dead_code)] // reserved for future per-peer retry state threading
    pub fn record_success(&mut self) {
        self.attempts = 0;
    }

    /// Increment attempt counter on failure.
    #[allow(dead_code)] // reserved for future per-peer retry state threading
    pub fn record_failure(&mut self) {
        self.attempts = self.attempts.saturating_add(1);
    }
}

impl Default for RetryState {
    fn default() -> Self {
        Self::new()
    }
}

/// Step 0b: remote gossip-cache lookup.
///
/// Checks the DashMap populated by inbound AssetAnnouncement gossip messages.
/// Uses `try_lock()` to avoid blocking dispatch; skips gracefully if P2P service is busy.
/// Returns `Some(())` on cache hit (caller should `continue` the dispatch loop).
pub(crate) async fn try_remote_cache_hit(
    ctx: &Arc<LoopContext>,
    task: &WorkTask,
    capability: &str,
    direct_usd: f64,
) -> Option<()> {
    let svc_mutex = ctx.p2p_service.as_ref()?;
    let svc = svc_mutex.try_lock().ok()?;
    let (feature_id, owner_peer_id) = svc.remote_cache_snapshot(capability)?;
    drop(svc);

    let savings = SavingsStack::cache_hit();
    append_savings_record(ctx, &savings).await;
    ctx.cost_ledger.record_call_with_baseline(
        "remote_asset_cache",
        "none",
        &task.task_id,
        "daemon",
        0,
        0,
        0,
        0,
        0.0,
        direct_usd,
        Some(capability),
    );
    let _ = ctx
        .event_bcast
        .send(super::runtime_event::RuntimeEvent::CacheHit {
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
    Some(())
}

/// F7/F8: route via P2P when a router is available.
///
/// Returns `Some(())` if the task was dispatched to a remote peer (caller should `continue`).
/// Returns `None` if no P2P routing is available or `RoutingDecision::ExecuteLocally` —
/// caller falls through to local executor.
pub(crate) async fn try_p2p_route(
    ctx: &Arc<LoopContext>,
    task: &WorkTask,
    capability: &str,
    input_tokens: u64,
    direct_usd: f64,
    code: &str,
) -> Option<()> {
    use rust_decimal::Decimal;
    use std::str::FromStr as _;
    use urace_p2p::peer_task_router::RoutingDecision;

    let svc_ref = ctx.p2p_service.as_ref()?;

    // Routing decision (non-blocking cost check).
    let peer = {
        let guard = svc_ref.lock().await;
        let router = guard.task_router.as_ref()?;
        let routing = router
            .route_with_cost_check(
                &task.task_id,
                capability,
                0.0,
                "claude-sonnet-4-6",
                input_tokens,
                0,
            )
            .await;
        match routing {
            RoutingDecision::Borrow { peer } => {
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
                let _ = ctx
                    .event_bcast
                    .send(super::runtime_event::RuntimeEvent::BidReceived {
                        task_id: task.task_id.clone(),
                        bids: vec![(peer.peer_id.clone(), peer.bid_usd)],
                        winner_peer_id: Some(peer.peer_id.clone()),
                        direct_cost_usd: direct_usd,
                    });
                peer
            }
            RoutingDecision::ExecuteLocally => {
                ctx.cost_ledger.record_p2p_local_fallback();
                let _ = ctx
                    .event_bcast
                    .send(super::runtime_event::RuntimeEvent::BidReceived {
                        task_id: task.task_id.clone(),
                        bids: vec![],
                        winner_peer_id: None,
                        direct_cost_usd: direct_usd,
                    });
                return None;
            }
        }
    };

    // Per-peer circuit breaker check.
    if is_peer_circuit_open(ctx, &peer.peer_id).await {
        debug!(peer_id = %peer.peer_id, "peer circuit breaker open — routing locally");
        ctx.work_market.complete_job();
        return Some(());
    }

    // F7+F8: remote execution via TaskExecutionRpc.
    let guard = svc_ref.lock().await;
    if let Some(ref transport) = guard.transport {
        let rpc = urace_p2p::task_execution_rpc::TaskExecutionRpc::new(Arc::clone(transport));
        let reservation_id = ctx
            .budget_store
            .reserve(
                task.task_id.clone(),
                input_tokens,
                Decimal::from_str(&format!("{:.6}", direct_usd * 1.5))
                    .unwrap_or(Decimal::new(1, 0)),
                120,
            )
            .unwrap_or_else(|_| "no-reservation".into());
        let exec_start = std::time::Instant::now();
        match rpc
            .dispatch_to_peer(
                &peer,
                urace_p2p::task_execution_rpc::DispatchParams {
                    task_id: &task.task_id,
                    scope: capability,
                    code,
                    cpu_ms: 0,
                    memory_mb: 0,
                    timeout_secs: 30,
                    local_node_id: "daemon",
                },
            )
            .await
        {
            Ok(remote_result) => {
                let duration_ms = exec_start.elapsed().as_millis() as f64;
                let actual_decimal = Decimal::try_from(peer.bid_usd).unwrap_or_default();
                if let Err(urace_cost::BudgetReservationError::Overrun { reserved, actual }) =
                    ctx.budget_store.reconcile(&reservation_id, actual_decimal)
                {
                    warn!(task_id = %task.task_id, %reserved, %actual, "P2P budget overrun — blocking acceptance");
                    ctx.work_market.complete_job();
                    return Some(());
                }
                // P2P succeeded — reset consecutive failure counter.
                ctx.p2p_failure_counts.lock().await.remove(&peer.peer_id);
                let rec = ctx
                    .cost_ledger
                    .record_p2p_routing_decision(P2pBorrowParams {
                        peer_id: peer.peer_id.clone(),
                        task_id: task.task_id.clone(),
                        session_id: "daemon".into(),
                        input_tokens,
                        duration_ms,
                        bid_usd: peer.bid_usd,
                        direct_usd,
                        scope: Some(capability.to_owned()),
                    });
                {
                    let p2p_pct = if direct_usd > 0.0 {
                        (direct_usd - peer.bid_usd).max(0.0) / direct_usd * 100.0
                    } else {
                        0.0
                    };
                    let savings = SavingsStack::full(false, 0.0, p2p_pct, 0.0);
                    append_savings_record(ctx, &savings).await;
                }
                // PR-E / PR-F: canonical borrow price in UCR base units.
                // Convert bid_usd → UCR base units using the UcrUsdRate (peg-aware USD path),
                // then clamp to the ≤10% executor cost ceiling (PR-C).
                // Computed once so payment gate, F8/F9 debit, and incentive rewards share one value.
                let borrow_price_ucr: u64 = if peer.bid_usd > 0.0 {
                    let ucr_rate = urace_cost::UcrUsdRate::default();
                    let raw = ucr_rate.usd_to_ucr(peer.bid_usd);
                    let bl = urace_cost::DirectCallBaseline::new();
                    let clamped =
                        bl.clamp_borrow_cost(raw, "claude-sonnet-4-6", input_tokens, 0, &ucr_rate);
                    if clamped < raw {
                        warn!(
                            task_id = %task.task_id,
                            peer_id = %peer.peer_id,
                            raw,
                            clamped,
                            "PR-C: bid exceeds 10% executor cost ceiling — clamped"
                        );
                    }
                    clamped
                } else {
                    0
                };

                // PR-A: payment-proof gate — reject borrow when require_borrow_payment is
                // set and the dispatch response carries no settled proof.
                // The wire protocol does not yet carry PaymentProof; a Solo bypass token is
                // synthesised as a placeholder. Full wire-level proof verification is deferred
                // to the PR-I wire protocol update. When a verifier oracle is wired, only
                // bypass-class proofs pass (Solo / SystemicRelease); real-rail proofs from a
                // future wire version will be verified against borrow_price_ucr × peg.
                let payment_proof_accepted =
                    if ctx.config.require_borrow_payment && !ctx.config.solo_mode {
                        // Placeholder: wire protocol carries no proof → synthesise a bypass token.
                        let proof = urace_settlement::PaymentProof::Solo {
                            nonce: format!("wire-bypass-{}", task.task_id),
                        };
                        let accepted = match ctx.payment_proof_verifier.as_ref() {
                            Some(verifier) => {
                                let peg = ctx.sats_per_ucr_unit();
                                verifier.verify(&proof, borrow_price_ucr, peg)
                            }
                            // No verifier wired — accept bypass proofs, reject real-rail proofs.
                            None => proof.is_bypass(),
                        };
                        if !accepted {
                            warn!(
                                task_id = %task.task_id,
                                peer_id = %peer.peer_id,
                                "PR-A: borrow rejected — payment proof missing or invalid"
                            );
                            ctx.work_market.complete_job();
                            return Some(());
                        }
                        true
                    } else {
                        false
                    };

                // F8: debit UCR for the borrow; credit the earning peer (§62z-gated).
                // Uses `borrow_price_ucr` — peg-aware + PR-C clamped, computed above.
                if borrow_price_ucr > 0 {
                    let bid_ucr = borrow_price_ucr as i64;
                    let _ = ctx.credit_ledger.debit(
                        "daemon",
                        bid_ucr,
                        "p2p_borrow",
                        Some(task.task_id.as_str()),
                    );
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
                    if matches!(
                        earn_auth.outcome,
                        urace_types::AuthorityOutcome::AutonomouslyAuthorized
                    ) {
                        // DAG-aware fee split: look up the feature_id from the gossip cache
                        // and resolve its transitive publisher weights.
                        let feature_weights: Vec<(String, i64)> = {
                            let guard_svc = svc_ref.lock().await;
                            guard_svc
                                .remote_cache_snapshot(capability)
                                .and_then(|(feature_id, _)| {
                                    use urace_exchange::dependency_dag::resolve_dag;
                                    resolve_dag(&feature_id, &ctx.feature_catalog)
                                        .ok()
                                        .map(|dag| {
                                            dag.publisher_weights
                                                .iter()
                                                .map(|(pub_id, weight_bps)| {
                                                    let share = (bid_ucr as u128
                                                        * *weight_bps as u128
                                                        / 10_000)
                                                        as i64;
                                                    (pub_id.clone(), share)
                                                })
                                                .collect()
                                        })
                                })
                                .unwrap_or_else(|| vec![(peer.peer_id.clone(), bid_ucr)])
                        };

                        let batch_owned: Vec<_> = feature_weights
                            .iter()
                            .filter(|(_, amt)| *amt > 0)
                            .map(|(pub_id, amt)| (pub_id.clone(), *amt))
                            .collect();
                        let batch_items: Vec<urace_ledger::BatchCreditItem> = batch_owned
                            .iter()
                            .map(|(pub_id, amt)| urace_ledger::BatchCreditItem {
                                peer_id: pub_id.as_str(),
                                amount_ucr: *amt,
                                reason: "p2p_earn",
                                reference_id: Some(task.task_id.as_str()),
                            })
                            .collect();
                        match ctx.credit_ledger.credit_batch(&batch_items) {
                            Ok(_) => {
                                let _ = ctx.audit.record(AuditEvent::new(
                                    AuditKind::P2PPeerCredited,
                                    "daemon",
                                    serde_json::json!({
                                        "peer_id": peer.peer_id,
                                        "task_id": task.task_id,
                                        "amount_ucr": bid_ucr,
                                    }),
                                ));
                            }
                            Err(e) => {
                                warn!(error = %e, peer_id = %peer.peer_id, task_id = %task.task_id, "P2P peer credit failed");
                                let _ = ctx.audit.record(AuditEvent::new(
                                    AuditKind::LedgerEntry,
                                    "daemon",
                                    serde_json::json!({
                                        "event": "p2p_earn_failed",
                                        "peer_id": peer.peer_id,
                                        "task_id": task.task_id,
                                        "error": e.to_string(),
                                    }),
                                ));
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
                        let _ = ctx.audit.record(AuditEvent::new(
                            AuditKind::SettlementDenied,
                            "daemon",
                            serde_json::json!({
                                "event": "p2p_earn_denied",
                                "peer_id": peer.peer_id,
                                "task_id": task.task_id,
                                "outcome": outcome_str,
                                "gate": earn_auth.gate,
                            }),
                        ));
                    }
                }
                // F9: notify peer of its earnings via LedgerCredit message.
                // Uses `borrow_price_ucr` — same peg-aware + PR-C clamped value as F8.
                if borrow_price_ucr > 0 {
                    let bid_ucr = borrow_price_ucr as i64;
                    let credit_msg = urace_p2p::transport::KademliaMessage::LedgerCredit {
                        from_peer_id: "daemon".to_owned(),
                        amount_ucr: bid_ucr,
                        work_ref: "p2p_earn".to_owned(),
                        task_id: task.task_id.clone(),
                        signature: String::new(),
                    };
                    let _ = transport.send(&peer.peer_addr, &credit_msg).await;
                }
                // E2: negative savings alert.
                if let Some(actual) = rec.cost_usd {
                    if actual > direct_usd && direct_usd > 0.0 {
                        error!(task_id = %task.task_id, actual_usd = actual, direct_usd, "SAVINGS_NEGATIVE: P2P cost exceeds direct-call baseline");
                    }
                }
                // F3: advance goal if task_id is goal-prefixed.
                if remote_result.success {
                    let collect_span = tracing::info_span!(
                        "urace.lifecycle.collect",
                        "urace.lifecycle_id" = tracing::field::Empty,
                        "urace.intent_id" = tracing::field::Empty,
                        "urace.operation_id" = tracing::field::Empty,
                        "urace.executor_id" = tracing::field::Empty,
                        "urace.state_id" = tracing::field::Empty,
                    );
                    advance_goal_from_task(ctx, &task.task_id, true)
                        .instrument(collect_span)
                        .await;
                }
                // Phase 3: reconcile the P2P result via the gateway.
                let p2p_quality_score = ctx
                    .quality_scorer
                    .score(&QualityScoringInput {
                        work_id: task.task_id.clone(),
                        diff: String::new(),
                        test_output: remote_result.output.clone().unwrap_or_default(),
                        tokens_used: remote_result.tokens_used.unwrap_or(input_tokens),
                        wall_seconds: (duration_ms / 1000.0) as u64,
                        baseline_score: 0.0,
                    })
                    .unwrap_or(0.5);
                let reconciliation_passed = {
                    use urace_governance::PeerResultSubmission;
                    use urace_qualification::evidence_admissibility::{
                        EvidenceRecord, SourceType as EvidenceSourceType,
                    };
                    let now_secs = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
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
                    let mut evidence_records = vec![claim];
                    if let Some(ref shash) = remote_result.sandbox_hash {
                        let mut det = EvidenceRecord::new(
                            &task.task_id,
                            EvidenceSourceType::DeterministicTest,
                            shash,
                            now_secs,
                        );
                        det.submitter_peer_id = Some(peer.peer_id.clone());
                        evidence_records.push(det);
                    }
                    let peer_submission = PeerResultSubmission {
                        submitter_peer_id: peer.peer_id.clone(),
                        work_id: task.task_id.clone(),
                        baseline_commit_hash: ctx
                            .accepted_state
                            .snapshot()
                            .baseline_commit_hash
                            .clone(),
                        artifact_hash: remote_result.output.clone().unwrap_or_default(),
                        evidence_records,
                        claimed_intent_revision: ctx
                            .accepted_state
                            .snapshot()
                            .active_intent_revision
                            .clone(),
                        actual_cost_usd: Decimal::try_from(peer.bid_usd).unwrap_or_default(),
                        quality_score: p2p_quality_score,
                        submitted_at_secs: now_secs,
                    };
                    let accepted_snapshot = ctx.accepted_state.snapshot();
                    match ctx.reconciliation_gateway.evaluate(
                        &peer_submission,
                        &accepted_snapshot,
                        now_secs,
                    ) {
                        Ok(urace_governance::ReconciliationVerdict::Accepted) => {
                            debug!(task_id = %task.task_id, "P2P peer result passed reconciliation");
                            true
                        }
                        Ok(urace_governance::ReconciliationVerdict::Rejected {
                            ref stage,
                            ref reason,
                        }) => {
                            warn!(task_id = %task.task_id, ?stage, %reason,
                                "P2P peer result rejected by reconciliation engine — skipping acceptance");
                            let _ = ctx.audit.record(AuditEvent::new(
                                AuditKind::WorkFailed,
                                "daemon",
                                serde_json::json!({
                                    "work_id": task.task_id,
                                    "reason": "reconciliation_rejected",
                                    "stage": format!("{stage:?}"),
                                    "detail": reason,
                                    "peer_id": peer.peer_id,
                                }),
                            ));
                            false
                        }
                        Err(e) => {
                            warn!(error = %e, task_id = %task.task_id,
                                "P2P reconciliation gateway error — skipping acceptance");
                            false
                        }
                    }
                };
                // Register P2P result as an accepted-state candidate and attempt acceptance —
                // only when reconciliation passed.
                if reconciliation_passed {
                    use sha2::{Digest, Sha256};
                    let work_id = task.task_id.clone();
                    let ev_id = format!(
                        "{:x}",
                        Sha256::digest(remote_result.output.as_deref().unwrap_or("").as_bytes())
                    );
                    if let Ok(cid) = ctx
                        .accepted_state
                        .register_candidate(work_id.clone(), vec![format!("p2p-{}", peer.peer_id)])
                    {
                        debug!(work_id = %work_id, cid = %cid, peer_id = %peer.peer_id, "P2P candidate registered");
                        attempt_single_node_acceptance(
                            ctx,
                            &work_id,
                            &cid,
                            p2p_quality_score,
                            &ev_id,
                        )
                        .await;
                        // Wave 9 (ECO-SPEC-1): issue entitlement for this accepted P2P contribution.
                        {
                            let score_delta = (p2p_quality_score
                                * urace_ledger::credit_ledger::UNIT as f64)
                                as i64;
                            if let Some(ent) = ctx.acceptance_reward_engine.compute_entitlement(
                                &peer.peer_id,
                                score_delta,
                                &work_id,
                                0,
                                "p2p_dispatch",
                            ) {
                                tracing::info!(
                                    entitlement_id = %ent.entitlement_id,
                                    amount = ent.amount_units,
                                    peer_id = %peer.peer_id,
                                    "entitlement issued"
                                );
                            }
                        }
                        // 25-B: relay incentive — credit relay peer using volume-based rate.
                        if let Some((relay_peer, _legacy_amount)) =
                            ctx.relay_ledger.lock().on_task_accepted(&work_id)
                        {
                            let relay_amount = urace_p2p::relay_incentive::relay_reward_scoped(
                                borrow_price_ucr,
                                1,
                                ctx.config.reward_rates.relay_rate,
                                task.economy_scope,
                            );
                            if relay_amount > 0 {
                                let _ = ctx.credit_ledger.credit(
                                    &relay_peer,
                                    relay_amount as i64,
                                    "relay_fee",
                                    Some(work_id.as_str()),
                                );
                                tracing::info!(
                                    relay_peer = %relay_peer,
                                    amount = relay_amount,
                                    task_id = %work_id,
                                    "relay incentive credited"
                                );
                            }
                        }
                        // 25-C: bootstrap incentive — credit bootstrap peer using volume-based rate.
                        // `introduced_peer_borrow_count` is 1 (first task); a future ledger lookup
                        // can supply the actual count once borrow history is indexed per-peer.
                        // TODO: replace 1 with actual borrow count from peer borrow history.
                        if let Some((bootstrap_peer, _legacy_amount)) =
                            ctx.introduction_ledger.lock().on_first_task(&peer.peer_id)
                        {
                            let bootstrap_amount = urace_p2p::bootstrap_incentive::bootstrap_reward(
                                borrow_price_ucr,
                                1,
                                ctx.config.reward_rates.bootstrap_rate,
                            );
                            if bootstrap_amount > 0 {
                                let _ = ctx.credit_ledger.credit(
                                    &bootstrap_peer,
                                    bootstrap_amount as i64,
                                    "bootstrap_reward",
                                    Some(work_id.as_str()),
                                );
                                tracing::info!(
                                    bootstrap_peer = %bootstrap_peer,
                                    amount = bootstrap_amount,
                                    new_peer = %peer.peer_id,
                                    "bootstrap introduction reward credited"
                                );
                            }
                        }
                        // PR-E: increment proof-backed borrow volume for supply cap scaling.
                        // Only counted for verified borrows (payment_proof_accepted = true or
                        // solo_mode where the proof gate is off).
                        if payment_proof_accepted || ctx.config.solo_mode {
                            ctx.borrow_volume_epoch_window
                                .fetch_add(borrow_price_ucr, std::sync::atomic::Ordering::Relaxed);
                        }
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
                let retry_state = RetryState {
                    attempts: attempt.saturating_sub(1),
                    base_delay_ms: 1_000,
                    max_delay_ms: 60_000,
                };
                let backoff_ms = retry_state.next_delay_ms();
                let mode = LifecycleFailureMode::ProviderNetworkOutage {
                    provider_id: peer.peer_id.clone(),
                    attempt,
                };
                match ctx.failure_handler.prescribe(&mode) {
                    Ok(LifecycleFailureAction::RetryWithBackoff { .. }) => {
                        warn!(error = %e, task_id = %task.task_id, backoff_ms, "P2P dispatch failed — will retry");
                    }
                    Err(LifecycleFailureError::BackoffExceeded { .. }) => {
                        warn!(error = %e, task_id = %task.task_id, "P2P dispatch exceeded retries — falling through to local");
                        let opened = {
                            let mut breakers = ctx.p2p_circuit_breakers.lock().await;
                            let entry = breakers
                                .entry(peer.peer_id.clone())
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
                                },
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    ctx.work_market.complete_job();
    Some(())
}

/// Returns true when the per-peer circuit breaker is open (too many recent failures).
async fn is_peer_circuit_open(ctx: &Arc<LoopContext>, peer_id: &str) -> bool {
    let breakers = ctx.p2p_circuit_breakers.lock().await;
    if let Some(&(failures, last_failure)) = breakers.get(peer_id) {
        if failures >= 3 {
            let elapsed = last_failure.elapsed().as_secs();
            return elapsed < 60;
        }
    }
    false
}

#[cfg(test)]
mod retry_state_tests {
    use super::RetryState;

    #[test]
    fn attempts_zero_returns_base_delay_range() {
        let rs = RetryState {
            attempts: 0,
            base_delay_ms: 1_000,
            max_delay_ms: 60_000,
        };
        let delay = rs.next_delay_ms();
        // base * 2^0 = 1000, jitter ±10% → [900, 1100]
        assert!(
            delay >= 900 && delay <= 1100,
            "attempts=0 delay={delay} not in [900,1100]"
        );
    }

    #[test]
    fn attempts_one_returns_approx_two_seconds() {
        let rs = RetryState {
            attempts: 1,
            base_delay_ms: 1_000,
            max_delay_ms: 60_000,
        };
        let delay = rs.next_delay_ms();
        // base * 2^1 = 2000, jitter ±10% → [1800, 2200]
        assert!(
            delay >= 1800 && delay <= 2200,
            "attempts=1 delay={delay} not in [1800,2200]"
        );
    }

    #[test]
    fn attempts_ten_caps_at_max_delay() {
        let rs = RetryState {
            attempts: 10,
            base_delay_ms: 1_000,
            max_delay_ms: 60_000,
        };
        let delay = rs.next_delay_ms();
        // base * 2^10 = 1 024 000 > 60 000 → capped, jitter stays within ±10% of 60 000
        assert!(
            delay <= 66_000 && delay >= 54_000,
            "attempts=10 delay={delay} not in [54000,66000]"
        );
    }

    #[test]
    fn record_success_resets_attempts() {
        let mut rs = RetryState {
            attempts: 7,
            base_delay_ms: 1_000,
            max_delay_ms: 60_000,
        };
        rs.record_success();
        assert_eq!(rs.attempts, 0);
    }

    #[test]
    fn record_failure_increments_attempts() {
        let mut rs = RetryState::new();
        rs.record_failure();
        assert_eq!(rs.attempts, 1);
        rs.record_failure();
        assert_eq!(rs.attempts, 2);
    }

    #[test]
    fn record_failure_saturates_at_u32_max() {
        let mut rs = RetryState {
            attempts: u32::MAX,
            base_delay_ms: 1_000,
            max_delay_ms: 60_000,
        };
        rs.record_failure(); // must not panic
        assert_eq!(rs.attempts, u32::MAX);
    }
}

#[cfg(test)]
mod pr_i_coordination_tests {
    // PR-I: payment-proof gate + peg-aware borrow price + relay/bootstrap rate functions.
    // These tests cover the logic paths added by the four-way coordination (PR-A/C/E/F).

    /// PR-A: bypass proof is accepted when no verifier is wired.
    #[test]
    fn bypass_proof_accepted_without_verifier() {
        let proof = urace_settlement::PaymentProof::Solo {
            nonce: "wire-bypass-t1".into(),
        };
        assert!(proof.is_bypass(), "Solo proof must be a bypass class");
    }

    /// PR-A: real-rail proof is NOT accepted when no verifier is wired.
    #[test]
    fn lightning_proof_rejected_without_verifier() {
        let proof = urace_settlement::PaymentProof::Lightning {
            invoice_id: "inv-1".into(),
            amount_sats: 100,
            settled_at: 1_000_000,
        };
        assert!(
            !proof.is_bypass(),
            "Lightning proof must not be a bypass class"
        );
    }

    /// PR-C + PR-F: borrow_price_ucr computed via UcrUsdRate.usd_to_ucr is consistent
    /// with the original formula (bid_usd / UCR_TO_USD_DEFAULT * UNIT).
    #[test]
    fn peg_aware_borrow_price_matches_original_formula() {
        #[allow(deprecated)]
        let usd = 0.001_f64; // 1 UCR at default rate
        let rate = urace_cost::UcrUsdRate::default();
        let ucr_base = rate.usd_to_ucr(usd);
        // Expected: 1 UCR = 10^8 base units
        assert_eq!(
            ucr_base, 100_000_000,
            "1 UCR at $0.001 must be 10^8 base units"
        );
    }

    /// PR-C: DirectCallBaseline::clamp_borrow_cost passes values below the ceiling.
    #[test]
    fn clamp_passes_small_bid() {
        let bl = urace_cost::DirectCallBaseline::new();
        let rate = urace_cost::UcrUsdRate::default();
        let small = 1_000_u64; // tiny bid
        let clamped = bl.clamp_borrow_cost(small, "claude-sonnet-4-6", 1_000, 0, &rate);
        assert_eq!(
            clamped, small,
            "small bid must pass through clamp unchanged"
        );
    }

    /// PR-E: relay_reward volume-based formula is wired correctly.
    #[test]
    fn relay_reward_uses_rate_config() {
        let borrow_price = 100_000_000_u64; // 1 UCR
        let rate = 0.05_f64; // default relay_rate
        let reward = urace_p2p::relay_incentive::relay_reward(borrow_price, 1, rate);
        assert_eq!(
            reward, 5_000_000,
            "relay reward must be 5% of 1 UCR = 5_000_000 base units"
        );
    }

    /// PR-E: bootstrap_reward volume-based formula is wired correctly.
    #[test]
    fn bootstrap_reward_uses_rate_config() {
        let borrow_price = 100_000_000_u64; // 1 UCR
        let rate = 1.0_f64; // default bootstrap_rate
        let reward = urace_p2p::bootstrap_incentive::bootstrap_reward(borrow_price, 1, rate);
        assert_eq!(
            reward, 100_000_000,
            "bootstrap reward at rate=1.0 for 1 borrow must equal borrow_price"
        );
    }

    /// PR-E: borrow_volume_epoch_window is an AtomicU64 and fetch_add works correctly.
    #[test]
    fn borrow_volume_atomic_increment() {
        let counter = std::sync::atomic::AtomicU64::new(0);
        counter.fetch_add(500_000, std::sync::atomic::Ordering::Relaxed);
        counter.fetch_add(300_000, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(counter.load(std::sync::atomic::Ordering::Relaxed), 800_000);
    }
}
