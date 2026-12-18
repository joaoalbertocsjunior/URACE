//! Settlement rail adapters — ECO-SPEC-6.
//!
//! Each adapter implements `RailAdapter` (distinct from the existing `RailHandler`
//! trait which uses a different call signature). `RailAdapter::submit` takes a
//! `SettlementInstruction` (ECO-SPEC-5) and returns a `SubmitReceipt` or `RailError`.
//!
//! - `LightningSettlementAdapter` — validates rail == Lightning, returns stub receipt.
//! - `EvmSettlementAdapter`       — validates rail == Evm, returns stub receipt.
//! - `BankSettlementAdapter`      — always returns `RailError::NotConfigured`.

use crate::instruction::{InstructionStatus, SettlementInstruction, SettlementRail};

// ── Receipt + Error ───────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct SubmitReceipt {
    pub receipt_id: String,
    /// Opaque reference from the external rail (payment hash, tx hash, transfer ref).
    pub external_ref: String,
    pub confirmed_at_ms: u64,
}

#[derive(Debug, PartialEq)]
pub enum RailError {
    /// Rail is not configured — operator must set it up before use.
    NotConfigured,
    /// Instruction addressed the wrong rail for this adapter.
    WrongRail { expected: &'static str, got: String },
    /// Instruction status is not `Pending`.
    InvalidStatus,
}

impl std::fmt::Display for RailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotConfigured => write!(f, "rail not configured"),
            Self::WrongRail { expected, got } => {
                write!(f, "wrong rail: expected {expected}, got {got}")
            }
            Self::InvalidStatus => write!(f, "instruction status is not Pending"),
        }
    }
}

// ── Trait ─────────────────────────────────────────────────────────────────────

/// Uniform interface for submitting a `SettlementInstruction` to an external rail.
pub trait RailAdapter: Send + Sync {
    fn submit(&self, instruction: &SettlementInstruction) -> Result<SubmitReceipt, RailError>;
}

// ── Lightning ─────────────────────────────────────────────────────────────────

pub struct LightningSettlementAdapter;

impl RailAdapter for LightningSettlementAdapter {
    fn submit(&self, instruction: &SettlementInstruction) -> Result<SubmitReceipt, RailError> {
        if instruction.status != InstructionStatus::Pending {
            return Err(RailError::InvalidStatus);
        }
        if instruction.rail != SettlementRail::Lightning {
            return Err(RailError::WrongRail {
                expected: "Lightning",
                got: format!("{:?}", instruction.rail),
            });
        }
        let now = now_ms();
        Ok(SubmitReceipt {
            receipt_id: format!("ln-receipt-{}", &instruction.instruction_id[..8]),
            external_ref: format!("payment_hash:stub:{}", instruction.entitlement_id),
            confirmed_at_ms: now,
        })
    }
}

// ── EVM ───────────────────────────────────────────────────────────────────────

pub struct EvmSettlementAdapter;

impl RailAdapter for EvmSettlementAdapter {
    fn submit(&self, instruction: &SettlementInstruction) -> Result<SubmitReceipt, RailError> {
        if instruction.status != InstructionStatus::Pending {
            return Err(RailError::InvalidStatus);
        }
        if instruction.rail != SettlementRail::Evm {
            return Err(RailError::WrongRail {
                expected: "Evm",
                got: format!("{:?}", instruction.rail),
            });
        }
        let now = now_ms();
        Ok(SubmitReceipt {
            receipt_id: format!("evm-receipt-{}", &instruction.instruction_id[..8]),
            external_ref: format!("0xstub:{}", instruction.entitlement_id),
            confirmed_at_ms: now,
        })
    }
}

// ── Bank ──────────────────────────────────────────────────────────────────────

/// Bank rail adapter — always returns `NotConfigured` (interface only).
/// A real implementation requires operator SEPA/ACH credentials.
pub struct BankSettlementAdapter;

impl RailAdapter for BankSettlementAdapter {
    fn submit(&self, _instruction: &SettlementInstruction) -> Result<SubmitReceipt, RailError> {
        Err(RailError::NotConfigured)
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruction::{SettlementInstructionBuilder, SettlementRail as InstrRail};
    use urace_economics::{EconomicEntitlement, EntitlementFundingSource, EntitlementReason};

    fn make_instruction(rail: InstrRail, dest: &str) -> SettlementInstruction {
        let ent = EconomicEntitlement {
            entitlement_id: "ent-test-01".to_owned(),
            account_id: "alice".to_owned(),
            amount_units: 100,
            reason: EntitlementReason::GovernanceReward,
            epoch: 0,
            authority_ref: "auth".to_owned(),
            created_at_ms: 0,
        };
        let funding = EntitlementFundingSource::new("pool-1", "pool-acct", 10_000);
        SettlementInstructionBuilder::build(&ent, &funding, dest, rail)
    }

    #[test]
    fn lightning_adapter_submits_ok() {
        let adapter = LightningSettlementAdapter;
        let instr = make_instruction(InstrRail::Lightning, "lnbc1...");
        let receipt = adapter.submit(&instr).unwrap();
        assert!(!receipt.receipt_id.is_empty());
        assert!(!receipt.external_ref.is_empty());
    }

    #[test]
    fn lightning_adapter_wrong_rail_errors() {
        let adapter = LightningSettlementAdapter;
        let instr = make_instruction(InstrRail::Evm, "0xABCD");
        let err = adapter.submit(&instr).unwrap_err();
        assert!(matches!(err, RailError::WrongRail { .. }));
    }

    #[test]
    fn evm_adapter_submits_ok() {
        let adapter = EvmSettlementAdapter;
        let instr = make_instruction(InstrRail::Evm, "0xABCD");
        let receipt = adapter.submit(&instr).unwrap();
        assert!(!receipt.receipt_id.is_empty());
        assert!(receipt.external_ref.starts_with("0xstub:"));
    }

    #[test]
    fn evm_adapter_wrong_rail_errors() {
        let adapter = EvmSettlementAdapter;
        let instr = make_instruction(InstrRail::Lightning, "lnbc1...");
        let err = adapter.submit(&instr).unwrap_err();
        assert!(matches!(err, RailError::WrongRail { .. }));
    }

    #[test]
    fn bank_adapter_always_not_configured() {
        let adapter = BankSettlementAdapter;
        let instr = make_instruction(InstrRail::Bank, "IBAN:DE00...");
        let err = adapter.submit(&instr).unwrap_err();
        assert_eq!(err, RailError::NotConfigured);
    }
}
