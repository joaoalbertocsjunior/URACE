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
use crate::payment_proof::PaymentProof;

// ── Receipt + Error ───────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct SubmitReceipt {
    pub receipt_id: String,
    /// Opaque reference from the external rail (payment hash, tx hash, transfer ref).
    pub external_ref: String,
    pub confirmed_at_ms: u64,
    /// Payment proof produced by the rail adapter; `None` for bank/unconfigured rails.
    pub payment_proof: Option<PaymentProof>,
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

#[cfg(feature = "lightning")]
pub struct LightningSettlementAdapter {
    /// Satoshis per UCR base unit — quoted amount = `instruction.amount_units * peg_rate`.
    pub peg_rate: u64,
}

#[cfg(feature = "lightning")]
impl LightningSettlementAdapter {
    pub fn new(peg_rate: u64) -> Self {
        Self { peg_rate }
    }
}

#[cfg(feature = "lightning")]
impl Default for LightningSettlementAdapter {
    fn default() -> Self {
        Self { peg_rate: 1 }
    }
}

#[cfg(feature = "lightning")]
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
        let amount_sats = instruction
            .amount_units
            .saturating_mul(instruction.peg_rate_snapshot);
        let now = now_ms();
        let invoice_id = format!("payment_hash:stub:{}", instruction.entitlement_id);
        let proof = PaymentProof::Lightning {
            invoice_id: invoice_id.clone(),
            amount_sats,
            settled_at: now / 1_000,
        };
        Ok(SubmitReceipt {
            receipt_id: format!("ln-receipt-{}", &instruction.instruction_id[..8]),
            external_ref: invoice_id,
            confirmed_at_ms: now,
            payment_proof: Some(proof),
        })
    }
}

// ── EVM ───────────────────────────────────────────────────────────────────────

pub struct EvmSettlementAdapter {
    /// Stablecoin smallest units per UCR base unit — quoted amount = `amount_units * peg_rate`.
    pub peg_rate: u64,
}

impl EvmSettlementAdapter {
    pub fn new(peg_rate: u64) -> Self {
        Self { peg_rate }
    }
}

impl Default for EvmSettlementAdapter {
    fn default() -> Self {
        Self { peg_rate: 1 }
    }
}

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
        let amount_wei = instruction
            .amount_units
            .saturating_mul(instruction.peg_rate_snapshot);
        let now = now_ms();
        let tx_hash = format!("0xstub:{}", instruction.entitlement_id);
        let proof = PaymentProof::Evm {
            tx_hash: tx_hash.clone(),
            block_num: 0,
            amount_wei,
        };
        Ok(SubmitReceipt {
            receipt_id: format!("evm-receipt-{}", &instruction.instruction_id[..8]),
            external_ref: tx_hash,
            confirmed_at_ms: now,
            payment_proof: Some(proof),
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

impl SubmitReceipt {
    /// Extract the `PaymentProof` if present.
    pub fn into_proof(self) -> Option<PaymentProof> {
        self.payment_proof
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
            borrow_ref: None,
            borrow_price_ucr_at_creation: 0,
            peg_rate_at_creation: 0,
        };
        let funding = EntitlementFundingSource::new("pool-1", "pool-acct", 10_000);
        SettlementInstructionBuilder::build(&ent, &funding, dest, rail)
    }

    #[cfg(feature = "lightning")]
    #[test]
    fn lightning_adapter_submits_ok() {
        let adapter = LightningSettlementAdapter::default();
        let instr = make_instruction(InstrRail::Lightning, "lnbc1...");
        let receipt = adapter.submit(&instr).unwrap();
        assert!(!receipt.receipt_id.is_empty());
        assert!(!receipt.external_ref.is_empty());
    }

    #[cfg(feature = "lightning")]
    #[test]
    fn lightning_adapter_wrong_rail_errors() {
        let adapter = LightningSettlementAdapter::default();
        let instr = make_instruction(InstrRail::Evm, "0xABCD");
        let err = adapter.submit(&instr).unwrap_err();
        assert!(matches!(err, RailError::WrongRail { .. }));
    }

    #[test]
    fn evm_adapter_submits_ok() {
        let adapter = EvmSettlementAdapter::default();
        let instr = make_instruction(InstrRail::Evm, "0xABCD");
        let receipt = adapter.submit(&instr).unwrap();
        assert!(!receipt.receipt_id.is_empty());
        assert!(receipt.external_ref.starts_with("0xstub:"));
    }

    #[test]
    fn evm_adapter_wrong_rail_errors() {
        let adapter = EvmSettlementAdapter::default();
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

    #[cfg(feature = "lightning")]
    #[test]
    fn lightning_adapter_custom_peg_rate() {
        let adapter = LightningSettlementAdapter::new(5);
        assert_eq!(adapter.peg_rate, 5);
        let instr = make_instruction(InstrRail::Lightning, "lnbc1...");
        // submit must succeed regardless of peg_rate value.
        assert!(adapter.submit(&instr).is_ok());
    }

    #[test]
    fn evm_adapter_custom_peg_rate() {
        let adapter = EvmSettlementAdapter::new(100);
        assert_eq!(adapter.peg_rate, 100);
        let instr = make_instruction(InstrRail::Evm, "0xBEEF");
        assert!(adapter.submit(&instr).is_ok());
    }
}
