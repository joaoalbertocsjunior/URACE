use std::sync::Arc;
use tracing::{debug, info, warn};
use urace_audit::{AuditEvent, AuditKind};
use urace_authority::authority::{Objective, resolve_with_config};
use urace_goals::MintSignal;
use urace_ledger::{AttestationSet, mint_amount_with_attestation};
use super::LoopContext;

pub(crate) async fn handle_mint_signal(ctx: &Arc<LoopContext>, signal: MintSignal, goal_id: &str) {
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
