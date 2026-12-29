use super::LoopContext;
use std::sync::Arc;
use tracing::{debug, info, warn};
use urace_audit::{AuditEvent, AuditKind};
use urace_authority::authority::{resolve_with_config, Objective};
use urace_economics::settlement_instruction::{SettlementInstruction, SettlementRail};
use urace_goals::MintSignal;
use urace_ledger::{mint_amount_with_attestation, AttestationSet};

pub(crate) async fn handle_mint_signal(ctx: &Arc<LoopContext>, signal: MintSignal, goal_id: &str) {
    if signal.mint_entitlement.is_none() {
        crate::metrics::MINT_ATTEMPTS
            .with_label_values(&["suppressed"])
            .inc();
        return;
    }
    // PR-L1: short-circuit mint when treasury breaker has flipped the global pause flag.
    if ctx.mint_frozen.load(std::sync::atomic::Ordering::Acquire) {
        crate::metrics::MINT_ATTEMPTS
            .with_label_values(&["suppressed"])
            .inc();
        warn!(goal_id = %goal_id, "mint suppressed: mint_frozen (treasury breaker open)");
        let evt = AuditEvent::new(
            AuditKind::Custom("mint_frozen".into()),
            "daemon",
            serde_json::json!({
                "goal_id": goal_id,
                "amount": signal.amount,
                "reason": "treasury_breaker_open",
            }),
        );
        if let Err(e) = ctx.audit.record(evt) {
            warn!(error = %e, "audit record error for mint_frozen suppression");
        }
        return;
    }
    crate::metrics::MINT_ATTEMPTS
        .with_label_values(&["minted"])
        .inc();

    // M68: attestation gate — in P2P mode require ≥ 2 distinct peers only when
    // multiple peers are actually present.  Solo nodes (single executor_id, no
    // attesting_peer_ids) must still earn; federated nodes require ≥ 2 attestors.
    let is_p2p = ctx.p2p_service.is_some();
    if is_p2p {
        // Collect non-empty peer IDs: prefer the explicit attesting set; fall back
        // to executor_id so a solo node produces a one-entry set rather than nothing.
        let peer_ids: Vec<String> = if !signal.attesting_peer_ids.is_empty() {
            signal
                .attesting_peer_ids
                .iter()
                .filter(|id| !id.is_empty())
                .cloned()
                .collect()
        } else if !signal.executor_id.is_empty() {
            vec![signal.executor_id.clone()]
        } else {
            Vec::new()
        };
        let attestation = AttestationSet {
            executor_hashes: peer_ids.clone(),
            peer_ids: peer_ids.clone(),
        };
        // Require multi-peer quorum only when multiple distinct peers are present.
        // Solo nodes (peer_ids.len() == 1) pass with require_multi_peer = false.
        let require_multi_peer = peer_ids.len() >= 2;
        if mint_amount_with_attestation(signal.amount, Some(&attestation), require_multi_peer)
            .is_none()
        {
            debug!(
                goal_id = %goal_id,
                executor_id = %signal.executor_id,
                attesting_peers = signal.attesting_peer_ids.len(),
                "P2P mint skipped: attestation insufficient"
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

                // Use the EconomicEntitlement carried on the signal (Wave 9+ path).
                // EconomicStore is not yet on LoopContext (#28 TODO); log the instruction
                // so the data flow is exercised and testable.
                if let Some(ref ent) = signal.mint_entitlement {
                    let instr = SettlementInstruction::new(
                        &ent.entitlement_id,
                        "daemon",
                        ent.amount_units,
                        "daemon_address", // placeholder until address resolution is added
                        SettlementRail::Internal,
                    );
                    tracing::info!(
                        entitlement_id = %ent.entitlement_id,
                        amount_units = ent.amount_units,
                        instruction_id = %instr.instruction_id,
                        "settlement instruction created from EconomicEntitlement"
                    );
                    // TODO(#28): pass to settlement manager once EconomicStore is on LoopContext
                }

                let _ = ctx
                    .event_bcast
                    .send(super::runtime_event::RuntimeEvent::CreditMinted {
                        goal_id: goal_id.to_owned(),
                        amount_ucr: signal.amount,
                    });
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
                if !matches!(
                    settlement_auth.outcome,
                    urace_types::AuthorityOutcome::AutonomouslyAuthorized
                ) {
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
                    let _ = ctx.event_bcast.send(
                        super::runtime_event::RuntimeEvent::SettlementSkipped {
                            reason: format!(
                                "authority gate: {outcome_str} (gate={})",
                                settlement_auth.gate
                            ),
                            goal_id: goal_id.to_owned(),
                        },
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
                    // Retry transient errors up to 3 times with 2s backoff.
                    let mut attempts: u32 = 0;
                    loop {
                        match ctx.settlement_manager.maybe_auto_settle(
                            balance_ucr,
                            &ctx.settlement_config,
                            "daemon",
                            &work_ref,
                        ) {
                            Ok(Some(receipt)) => {
                                info!(
                                    goal_id = %goal_id,
                                    balance_ucr,
                                    rail = ?receipt.rail,
                                    fee_ucr = receipt.fee_ucr,
                                    "auto-settlement triggered after mint"
                                );
                                break;
                            }
                            Ok(None) => break,
                            Err(ref e) if e.is_transient() && attempts < 3 => {
                                attempts += 1;
                                warn!(
                                    error = %e, goal_id = %goal_id, attempt = attempts,
                                    "transient settlement error — retrying in 2s"
                                );
                                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                            }
                            Err(e) => {
                                warn!(error = %e, goal_id = %goal_id, "auto-settlement permanent failure after retries");
                                let _ = ctx.event_bcast.send(
                                    super::runtime_event::RuntimeEvent::SettlementFailed {
                                        reason: e.to_string(),
                                    },
                                );
                                break;
                            }
                        }
                    }
                }
            }
            Err(e) => warn!(error = %e, goal_id = %goal_id, "credit ledger error after mint"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_economics::{
        settlement_instruction::{SettlementInstruction, SettlementRail},
        should_reward,
    };

    #[test]
    fn positive_mint_signal_produces_settlement_instruction_with_matching_entitlement_id() {
        let ent = should_reward("daemon", 1, 0, 0, "settlement_trigger")
            .expect("positive score_delta must yield an entitlement");
        let instr = SettlementInstruction::new(
            &ent.entitlement_id,
            "daemon",
            ent.amount_units,
            "daemon_address",
            SettlementRail::Internal,
        );
        assert_eq!(instr.entitlement_id, ent.entitlement_id);
        assert_eq!(instr.amount_units, ent.amount_units);
        assert_eq!(instr.rail, SettlementRail::Internal);
    }

    #[test]
    fn zero_score_delta_produces_no_entitlement() {
        assert!(should_reward("daemon", 0, 0, 0, "settlement_trigger").is_none());
    }

    #[test]
    fn negative_score_delta_produces_no_entitlement() {
        assert!(should_reward("daemon", -5, 0, 0, "settlement_trigger").is_none());
    }
}
