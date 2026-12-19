//! End-to-end integration test: AutoApprovalPolicy → EconomicEntitlement → SettlementInstruction.
//!
//! Validates that a qualifying entitlement passes auto-approval and produces a
//! well-formed SettlementInstruction without requiring a live rail.

#[cfg(test)]
mod tests {
    use urace_config::{AutoApprovalDecision, AutoApprovalPolicy, AutoApprover};
    use urace_economics::{EconomicEntitlement, EntitlementFundingSource, EntitlementReason};
    use crate::instruction::{
        InstructionStatus, SettlementInstructionBuilder, SettlementRail as EcoRail,
    };

    fn make_entitlement(amount_units: u64) -> EconomicEntitlement {
        EconomicEntitlement::new(
            "peer-alice",
            amount_units,
            EntitlementReason::ContributionReward { score_delta: 1 },
            1,
            "authority-ref-001",
        )
    }

    fn make_funding() -> EntitlementFundingSource {
        EntitlementFundingSource::new("pool-main", "reward-pool-acct", 100_000_000_000)
    }

    /// Full chain: policy evaluation → entitlement → instruction field assertions.
    #[test]
    fn auto_approval_to_settlement_instruction_e2e() {
        // Step 1: qualifying entitlement (amount > 0, valid entitlement_id).
        let amount: u64 = 1_000_000; // 0.01 UCR
        let entitlement = make_entitlement(amount);
        assert!(amount > 0, "entitlement amount must be positive");
        assert!(!entitlement.entitlement_id.is_empty(), "entitlement_id must be non-empty");

        // Step 2: auto-approval evaluation against the default policy.
        let policy = AutoApprovalPolicy::default();
        let decision = AutoApprover::evaluate(
            &policy,
            0.5,  // score_delta > 0.15 threshold
            2,    // evidence_grade == min_evidence_grade
            3,    // peer_attestations == min_peer_attestations
            amount,
            0,    // epoch_spend_so_far
        );
        assert!(
            matches!(decision, AutoApprovalDecision::Approved { .. }),
            "expected Approved, got {decision:?}",
        );

        // Step 3: build a SettlementInstruction from the entitlement.
        let funding = make_funding();
        let destination = "lnbc1payable_node_pubkey_fixture";
        let instruction = SettlementInstructionBuilder::build(
            &entitlement,
            &funding,
            destination,
            EcoRail::Lightning,
        );

        // Step 4: idempotency_key must be non-empty.
        assert!(
            !instruction.idempotency_key.is_empty(),
            "idempotency_key must be non-empty",
        );

        // Step 5: status must start as Pending.
        assert_eq!(
            instruction.status,
            InstructionStatus::Pending,
            "instruction status must start as Pending",
        );

        // Bonus: instruction carries the correct entitlement reference.
        assert_eq!(instruction.entitlement_id, entitlement.entitlement_id);
        assert_eq!(instruction.amount_units, amount);
        assert_eq!(instruction.account_id, "peer-alice");
    }

    /// Budget cap gate: an entitlement that pushes epoch spend over the cap is rejected.
    #[test]
    fn budget_cap_blocks_auto_approval() {
        let policy = AutoApprovalPolicy::default(); // cap = 10_000_000_000
        let decision = AutoApprover::evaluate(
            &policy,
            0.5,
            2,
            3,
            600_000_000,       // new entitlement
            9_500_000_000,     // already spent this epoch
        );
        assert!(
            matches!(decision, AutoApprovalDecision::RequiresManualReview { .. }),
            "expected RequiresManualReview when budget cap exceeded, got {decision:?}",
        );
    }

    /// Determinism: the same (entitlement, destination) pair always yields the
    /// same idempotency_key, making duplicate submissions safe.
    #[test]
    fn idempotency_key_is_deterministic() {
        let entitlement = make_entitlement(500_000);
        let funding = make_funding();
        let dest = "evm:0xdeadbeef";

        let instr1 = SettlementInstructionBuilder::build(
            &entitlement,
            &funding,
            dest,
            EcoRail::Evm,
        );
        let instr2 = SettlementInstructionBuilder::build(
            &entitlement,
            &funding,
            dest,
            EcoRail::Evm,
        );

        assert_eq!(instr1.idempotency_key, instr2.idempotency_key);
        assert_eq!(instr1.instruction_id, instr2.instruction_id);
    }
}
