use std::str::FromStr as _;
use std::sync::Arc;
use tracing::{debug, warn, Instrument as _};
use urace_audit::{AuditEvent, AuditKind};
use urace_executor::{LifecycleFailureAction, LifecycleFailureMode};
use urace_qualification::QualityScoringInput;
use urace_types::{BoundedWorkRequestBuilder, ExecutionStatus, ExecutorAdapter as _};
use urace_work::WorkTask;

use super::work_dispatch::requeue_goal_below_threshold;
use super::{advance_goal_from_task, attempt_single_node_acceptance, utc_now, LoopContext};

/// Dispatch a task via the OpenHands adapter.  Returns `true` if the task was
/// handled (regardless of success/failure).
pub(super) async fn dispatch_via_openhands(
    ctx: &Arc<LoopContext>,
    task: &WorkTask,
    capability: &str,
    code: &str,
    input_tokens: u64,
    direct_usd: f64,
) -> bool {
    use rust_decimal::Decimal;
    use secrecy::SecretString;

    let adapter = match ctx.openhands_adapter.as_ref() {
        Some(a) => Arc::clone(a),
        None => return false,
    };

    // E4: Before dispatching to the executor, route the task through the
    // cheaper-of selector. When the selector prefers a non-executor
    // strategy, skip the OpenHands submit entirely. Disabled by default
    // (`ctx.config.resolve_selector.cheaper_of_enabled == false`) → no-op.
    if ctx.config.resolve_selector.cheaper_of_enabled {
        let inputs = urace_exchange::FreeformCostInputs {
            free_available: false,
            caller_credit_ucr: 0,
            executor_cost_ucr: Some(input_tokens),
            escrow_cost_ucr: None,
            borrow_price_ucr: None,
        };
        let prompt = if code.trim().is_empty() {
            capability
        } else {
            code
        };
        match urace_exchange::resolve_freeform_prompt(
            &ctx.config.resolve_selector,
            &ctx.feature_catalog,
            prompt,
            &inputs,
        ) {
            Ok(res) if res.decision.strategy != urace_exchange::ResolveStrategy::ExecutorDirect => {
                debug!(
                    task_id = %task.task_id,
                    strategy = ?res.decision.strategy,
                    matched_atom = ?res.matched_atom_id,
                    "resolver deferred — skipping OpenHands executor dispatch"
                );
                ctx.work_market.complete_job();
                return true;
            }
            Ok(_) | Err(_) => { /* ExecutorDirect or disabled/infeasible → fall through */ }
        }
    }

    let oh_bid = urace_work::WorkBid {
        bid_id: uuid::Uuid::new_v4().to_string(),
        executor_peer_id: "daemon".into(),
        task_id: task.task_id.clone(),
        bid_price_ucr: 0,
        capabilities: task.required_capabilities.clone(),
        submitted_at: utc_now(),
        economy_scope: task.economy_scope,
    };
    if ctx.work_market.submit_bid(oh_bid).is_err() {
        ctx.work_market.complete_job();
        return true;
    }
    if ctx.work_market.select_winner(&task.task_id).is_err() {
        ctx.work_market.complete_job();
        return true;
    }

    let oh_reservation_id = ctx
        .budget_store
        .reserve(
            task.task_id.clone(),
            input_tokens,
            Decimal::from_str(&format!("{:.6}", direct_usd * 1.5)).unwrap_or(Decimal::new(1, 0)),
            120,
        )
        .unwrap_or_else(|_| "no-reservation".into());

    let req = match BoundedWorkRequestBuilder::new(
        &task.task_id,
        SecretString::new(String::new()),
        Decimal::new(100, 0),
        120,
        "",
        code,
    )
    .build()
    {
        Ok(r) => r,
        Err(e) => {
            warn!(error = %e, task_id = %task.task_id, "failed to build BoundedWorkRequest for OpenHands");
            ctx.work_market.complete_job();
            return true;
        }
    };

    let exec_start = std::time::Instant::now();
    let oh_result = tokio::task::spawn_blocking(move || {
        let handle = adapter.submit(req)?;
        adapter.collect(&handle)
    })
    .await;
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
            let oh_baseline_score = ctx
                .accepted_state
                .snapshot()
                .accepted_contributions
                .iter()
                .rev()
                .find(|c| c.work_id == task.task_id)
                .map(|c| c.quality_gate_score)
                .unwrap_or(0.0);
            if succeeded && quality_score < oh_baseline_score - 0.05 {
                warn!(task_id = %task.task_id, quality_score, baseline_score = oh_baseline_score,
                      "regression detected (OpenHands): quality below previous accepted score");
                let _ =
                    ctx.event_bcast
                        .send(super::runtime_event::RuntimeEvent::RegressionDetected {
                            task_id: task.task_id.clone(),
                            previous_score: oh_baseline_score,
                            current_score: quality_score,
                        });
                let _ = ctx.audit.record(AuditEvent::new(
                    AuditKind::WorkFailed,
                    "daemon",
                    serde_json::json!({"work_id": task.task_id, "reason": "regression",
                        "previous_score": oh_baseline_score, "current_score": quality_score}),
                ));
                ctx.work_market.complete_job();
                return true;
            }
            let quality_threshold = ctx.config.auto_goals.quality_threshold;
            let oh_result_hash = {
                use sha2::{Digest, Sha256};
                format!(
                    "{:x}",
                    Sha256::digest(result.output.as_deref().unwrap_or("").as_bytes())
                )
            };
            if succeeded && quality_score >= quality_threshold {
                use urace_governance::{ReconciliationInput, ReconciliationVerdict};
                use urace_qualification::evidence_admissibility::{
                    EvidenceRecord, SourceType as EvidSrc,
                };
                let now_secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let accepted_snap = ctx.accepted_state.snapshot();
                let recon_input = ReconciliationInput {
                    work_id: task.task_id.clone(),
                    baseline_commit_hash: accepted_snap.baseline_commit_hash.clone(),
                    authority_grant_id: "daemon-local".to_string(),
                    authority_grant_expires_secs: u64::MAX,
                    artifact_hash: oh_result_hash.clone(),
                    evidence_records: vec![EvidenceRecord::new(
                        &task.task_id,
                        EvidSrc::DeterministicTest,
                        &oh_result_hash,
                        now_secs,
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
                    now_secs,
                ) {
                    Ok(ReconciliationVerdict::Accepted) => true,
                    Ok(ReconciliationVerdict::Rejected {
                        ref stage,
                        ref reason,
                    }) => {
                        warn!(task_id = %task.task_id, ?stage, %reason,
                            "OpenHands result rejected by reconciliation — skipping acceptance");
                        let _ = ctx.audit.record(AuditEvent::new(AuditKind::WorkFailed, "daemon",
                            serde_json::json!({"work_id": task.task_id, "reason": "reconciliation_rejected",
                                "stage": format!("{stage:?}"), "detail": reason})));
                        false
                    }
                    Err(e) => {
                        warn!(error = %e, task_id = %task.task_id, "OpenHands reconciliation error");
                        false
                    }
                };
                if recon_passed {
                    if let Ok(cid) = ctx.accepted_state.register_candidate(
                        task.task_id.clone(),
                        vec![format!("openhands-{}", task.task_id)],
                    ) {
                        attempt_single_node_acceptance(
                            ctx,
                            &task.task_id,
                            &cid,
                            quality_score,
                            &oh_result_hash,
                        )
                        .await;
                    }
                }
                let collect_span = tracing::info_span!(
                    "urace.lifecycle.collect",
                    "urace.lifecycle_id" = tracing::field::Empty,
                    "urace.intent_id" = tracing::field::Empty,
                    "urace.operation_id" = tracing::field::Empty,
                    "urace.executor_id" = tracing::field::Empty,
                    "urace.state_id" = tracing::field::Empty
                );
                advance_goal_from_task(ctx, &task.task_id, true)
                    .instrument(collect_span)
                    .await;
                register_accepted_asset(ctx, &task.task_id, capability, &oh_result_hash).await;
            } else if succeeded && quality_score < quality_threshold {
                requeue_goal_below_threshold(ctx, &task.task_id, quality_score, quality_threshold)
                    .await;
            }
            ctx.cost_ledger.record_call_with_baseline(
                "openhands",
                "claude-sonnet-4-6",
                &task.task_id,
                "daemon",
                result.tokens_used,
                0,
                0,
                0,
                0.0,
                direct_usd,
                Some(capability),
            );
            let oh_actual = Decimal::from_str(&format!("{:.6}", direct_usd)).unwrap_or_default();
            if let Err(urace_cost::BudgetReservationError::Overrun { reserved, actual }) =
                ctx.budget_store.reconcile(&oh_reservation_id, oh_actual)
            {
                warn!(task_id = %task.task_id, %reserved, %actual, "OpenHands budget overrun");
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
                if matches!(
                    action,
                    LifecycleFailureAction::RejectAndRecordNegativeEvidence { .. }
                ) {
                    let _ = ctx.audit.record(AuditEvent::new(
                        AuditKind::WorkFailed,
                        "daemon",
                        serde_json::json!({"work_id": task.task_id, "reason": "failed_quality_gate",
                            "gate_reason": e.to_string()}),
                    ));
                }
            }
        }
        Err(e) => warn!(error = %e, task_id = %task.task_id, "OpenHands spawn_blocking failed"),
    }
    ctx.work_market.complete_job();
    true
}

/// Register an accepted work result in the asset registry and feature index.
pub(super) async fn register_accepted_asset(
    ctx: &Arc<LoopContext>,
    task_id: &str,
    capability: &str,
    result_hash: &str,
) {
    if !ctx.config.capability_flags.p2p_sell_enabled {
        return;
    }
    let Some(ref registry) = ctx.asset_registry else {
        return;
    };
    let tag = capability.to_owned();
    let _ = registry.register(
        task_id,
        "daemon",
        Some(result_hash),
        None,
        vec![tag.clone()],
    );
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let entry = urace_state::feature_index::FeatureIndexEntry {
        feature_id: task_id.to_owned(),
        capability_tag: tag.clone(),
        owner_peer_id: "daemon".to_owned(),
        fingerprint: result_hash.to_owned(),
        registered_at_unix: now_unix,
        borrow_count: 0,
    };
    let _ = ctx.feature_index.append(&entry);
    let _ = ctx
        .event_bcast
        .send(super::runtime_event::RuntimeEvent::AssetRegistered {
            feature_id: task_id.to_owned(),
            capability_tag: tag.clone(),
            owner_peer_id: "daemon".to_owned(),
        });
    if let Some(ref tx) = ctx.asset_announce_tx {
        let _ = tx.try_send(urace_p2p::p2p_service::AssetAnnouncementMsg {
            feature_id: task_id.to_owned(),
            capability_tag: tag,
            owner_peer_id: "daemon".to_owned(),
            shard_commitments: vec![],
            transitive_dep_count: 0,
        });
    }
}
