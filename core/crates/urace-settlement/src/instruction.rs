//! Settlement instruction model — ECO-SPEC-5.
//!
//! `SettlementInstructionBuilder::build` produces an instruction whose
//! `instruction_id` and `idempotency_key` are deterministic: same
//! `entitlement_id` + `destination` always yields the same value, so a
//! second call is idempotent and safe to submit again.

use sha2::{Digest, Sha256};
use urace_economics::{EconomicEntitlement, EntitlementFundingSource};

// ── Rail + status enums ───────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SettlementRail {
    Lightning,
    Evm,
    Bank,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum InstructionStatus {
    Pending,
    Submitted,
    Confirmed,
    Failed,
}

// ── Instruction ───────────────────────────────────────────────────────────────

/// A fully-specified instruction for external rail settlement.
///
/// `instruction_id` is derived deterministically from `entitlement_id + destination`
/// so the same entitlement sent to the same destination always yields the same id.
///
/// `peg_rate_snapshot` captures the peg rate at build time (sats or stablecoin units per
/// UCR base unit, depending on rail). Replayed instructions settle at the peg-of-record
/// from when they were built — they are NOT retroactively repriced if the peg changes.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SettlementInstruction {
    pub instruction_id: String,
    pub entitlement_id: String,
    pub account_id: String,
    pub amount_units: u64,
    pub rail: SettlementRail,
    /// Rail-specific recipient (Lightning node pubkey, EVM address, IBAN, etc.).
    pub destination: String,
    /// Idempotency key — same hash as `instruction_id`.
    pub idempotency_key: String,
    pub status: InstructionStatus,
    pub created_at_ms: u64,
    /// Peg rate at the time this instruction was built (sats per UCR unit for Lightning;
    /// stablecoin units per UCR unit for EVM). Frozen at build time — never updated.
    #[serde(default = "default_peg_rate_snapshot")]
    pub peg_rate_snapshot: u64,
    /// Oracle ID that validated pool backing at settlement time; `None` for pre-PR-B legacy rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool_backing_oracle_id: Option<String>,
}

fn default_peg_rate_snapshot() -> u64 {
    1
}

// ── Builder ───────────────────────────────────────────────────────────────────

pub struct SettlementInstructionBuilder;

impl SettlementInstructionBuilder {
    /// Build a `SettlementInstruction` from an entitlement, its funding source,
    /// a destination address, and the settlement rail.
    ///
    /// The `instruction_id` and `idempotency_key` are both set to
    /// `hex(sha256(entitlement_id + "|" + destination))` — deterministic and
    /// collision-resistant for any distinct (entitlement, destination) pair.
    ///
    /// `peg_rate_snapshot` is frozen at build time and not updated when the peg changes.
    pub fn build(
        entitlement: &EconomicEntitlement,
        funding: &EntitlementFundingSource,
        destination: &str,
        rail: SettlementRail,
    ) -> SettlementInstruction {
        Self::build_with_peg(entitlement, funding, destination, rail, 1)
    }

    /// Build with an explicit peg rate snapshot.
    ///
    /// Pass the current `PegConfig::lightning_sats_per_ucr_unit` (Lightning rail) or
    /// `PegConfig::stablecoin_units_per_ucr_unit` (EVM rail) so the instruction
    /// records the peg-of-record at creation time.
    pub fn build_with_peg(
        entitlement: &EconomicEntitlement,
        funding: &EntitlementFundingSource,
        destination: &str,
        rail: SettlementRail,
        peg_rate_snapshot: u64,
    ) -> SettlementInstruction {
        let _ = funding; // funding_source_id used by store layer, not embedded here
        let id = deterministic_id(&entitlement.entitlement_id, destination);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        SettlementInstruction {
            instruction_id: id.clone(),
            entitlement_id: entitlement.entitlement_id.clone(),
            account_id: entitlement.account_id.clone(),
            amount_units: entitlement.amount_units,
            rail,
            destination: destination.to_owned(),
            idempotency_key: id,
            status: InstructionStatus::Pending,
            created_at_ms: now,
            peg_rate_snapshot,
            pool_backing_oracle_id: None,
        }
    }
}

/// Compute `hex(sha256(entitlement_id + "|" + destination))`.
fn deterministic_id(entitlement_id: &str, destination: &str) -> String {
    let mut h = Sha256::new();
    h.update(entitlement_id.as_bytes());
    h.update(b"|");
    h.update(destination.as_bytes());
    hex::encode(h.finalize())
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use urace_economics::{EntitlementFundingSource, EntitlementReason};

    fn make_entitlement(id: &str) -> EconomicEntitlement {
        EconomicEntitlement {
            entitlement_id: id.to_owned(),
            account_id: "alice".to_owned(),
            amount_units: 500,
            reason: EntitlementReason::GovernanceReward,
            epoch: 1,
            authority_ref: "auth-ref".to_owned(),
            created_at_ms: 0,
            borrow_ref: None,
            borrow_price_ucr_at_creation: 0,
            peg_rate_at_creation: 0,
        }
    }

    fn make_funding() -> EntitlementFundingSource {
        EntitlementFundingSource::new("pool-1", "pool-acct", 10_000)
    }

    #[test]
    fn same_inputs_produce_same_instruction_id() {
        let ent = make_entitlement("ent-aaa");
        let funding = make_funding();
        let instr1 = SettlementInstructionBuilder::build(
            &ent,
            &funding,
            "lnbc1...",
            SettlementRail::Lightning,
        );
        let instr2 = SettlementInstructionBuilder::build(
            &ent,
            &funding,
            "lnbc1...",
            SettlementRail::Lightning,
        );
        assert_eq!(instr1.instruction_id, instr2.instruction_id);
        assert_eq!(instr1.idempotency_key, instr2.idempotency_key);
    }

    #[test]
    fn different_destination_produces_different_instruction_id() {
        let ent = make_entitlement("ent-bbb");
        let funding = make_funding();
        let instr1 = SettlementInstructionBuilder::build(
            &ent,
            &funding,
            "destination-A",
            SettlementRail::Evm,
        );
        let instr2 = SettlementInstructionBuilder::build(
            &ent,
            &funding,
            "destination-B",
            SettlementRail::Evm,
        );
        assert_ne!(instr1.instruction_id, instr2.instruction_id);
    }

    #[test]
    fn different_entitlement_produces_different_instruction_id() {
        let ent1 = make_entitlement("ent-ccc");
        let ent2 = make_entitlement("ent-ddd");
        let funding = make_funding();
        let instr1 = SettlementInstructionBuilder::build(
            &ent1,
            &funding,
            "same-dest",
            SettlementRail::Bank,
        );
        let instr2 = SettlementInstructionBuilder::build(
            &ent2,
            &funding,
            "same-dest",
            SettlementRail::Bank,
        );
        assert_ne!(instr1.instruction_id, instr2.instruction_id);
    }

    #[test]
    fn instruction_status_starts_pending() {
        let ent = make_entitlement("ent-eee");
        let funding = make_funding();
        let instr = SettlementInstructionBuilder::build(
            &ent,
            &funding,
            "addr",
            SettlementRail::Lightning,
        );
        assert_eq!(instr.status, InstructionStatus::Pending);
    }

    #[test]
    fn instruction_id_equals_idempotency_key() {
        let ent = make_entitlement("ent-fff");
        let funding = make_funding();
        let instr = SettlementInstructionBuilder::build(
            &ent,
            &funding,
            "addr",
            SettlementRail::Evm,
        );
        assert_eq!(instr.instruction_id, instr.idempotency_key);
    }

    #[test]
    fn build_default_peg_rate_snapshot_is_one() {
        let ent = make_entitlement("ent-peg-1");
        let funding = make_funding();
        let instr = SettlementInstructionBuilder::build(
            &ent,
            &funding,
            "lnbc1...",
            SettlementRail::Lightning,
        );
        assert_eq!(instr.peg_rate_snapshot, 1, "default peg snapshot must be 1 (identity)");
    }

    #[test]
    fn build_with_peg_snapshot_stores_rate() {
        let ent = make_entitlement("ent-peg-2");
        let funding = make_funding();
        let instr = SettlementInstructionBuilder::build_with_peg(
            &ent,
            &funding,
            "0xdeadbeef",
            SettlementRail::Evm,
            42,
        );
        assert_eq!(instr.peg_rate_snapshot, 42);
    }

    #[test]
    fn peg_snapshot_is_frozen_independent_of_destination() {
        let ent = make_entitlement("ent-peg-3");
        let funding = make_funding();
        let instr1 = SettlementInstructionBuilder::build_with_peg(
            &ent, &funding, "dest-A", SettlementRail::Lightning, 10,
        );
        let instr2 = SettlementInstructionBuilder::build_with_peg(
            &ent, &funding, "dest-B", SettlementRail::Lightning, 10,
        );
        // Different destinations → different ids, but same frozen rate.
        assert_ne!(instr1.instruction_id, instr2.instruction_id);
        assert_eq!(instr1.peg_rate_snapshot, instr2.peg_rate_snapshot);
    }
}
