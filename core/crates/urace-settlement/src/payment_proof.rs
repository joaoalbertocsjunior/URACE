//! Payment proof types for borrow settlement gate.
//!
//! Every borrow flow must carry a `PaymentProof` that is verified by
//! `SettlementManager::verify_payment_proof` before UCR entitlements are created.
//! `SystemicRelease` and `Solo` variants bypass the real-rail requirement —
//! the former for PR-D equity release flows, the latter for solo-mode operation.

use serde::{Deserialize, Serialize};

/// Proof of a completed real-money payment for a borrow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PaymentProof {
    /// Lightning Network payment settled on-rail.
    Lightning {
        invoice_id: String,
        amount_sats: u64,
        /// Unix timestamp (seconds) when payment was confirmed.
        settled_at: u64,
    },
    /// EVM on-chain token transfer.
    Evm {
        tx_hash: String,
        block_num: u64,
        amount_wei: u64,
    },
    /// PR-D equity-release bypass — no real rail needed.
    SystemicRelease { nonce: String },
    /// Solo-mode bypass — no real rail needed.
    Solo { nonce: String },
}

impl PaymentProof {
    /// Amount paid expressed in the rail's native smallest unit.
    ///
    /// Returns 0 for `SystemicRelease` and `Solo` (no real payment occurred).
    pub fn amount_in_rail_units(&self) -> u64 {
        match self {
            Self::Lightning { amount_sats, .. } => *amount_sats,
            Self::Evm { amount_wei, .. } => *amount_wei,
            Self::SystemicRelease { .. } | Self::Solo { .. } => 0,
        }
    }

    /// Unique stable identifier for ledger recording.
    pub fn proof_id(&self) -> String {
        match self {
            Self::Lightning { invoice_id, .. } => format!("ln:{invoice_id}"),
            Self::Evm {
                tx_hash, block_num, ..
            } => format!("evm:{tx_hash}:{block_num}"),
            Self::SystemicRelease { nonce } => format!("systemic:{nonce}"),
            Self::Solo { nonce } => format!("solo:{nonce}"),
        }
    }

    /// Whether this proof variant bypasses real-rail verification.
    pub fn is_bypass(&self) -> bool {
        matches!(self, Self::SystemicRelease { .. } | Self::Solo { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lightning_proof_id_has_ln_prefix() {
        let p = PaymentProof::Lightning {
            invoice_id: "inv-abc".into(),
            amount_sats: 100,
            settled_at: 1_000_000,
        };
        assert!(p.proof_id().starts_with("ln:"));
        assert_eq!(p.amount_in_rail_units(), 100);
        assert!(!p.is_bypass());
    }

    #[test]
    fn evm_proof_id_has_evm_prefix() {
        let p = PaymentProof::Evm {
            tx_hash: "0xabc".into(),
            block_num: 42,
            amount_wei: 500,
        };
        assert!(p.proof_id().starts_with("evm:"));
        assert_eq!(p.amount_in_rail_units(), 500);
        assert!(!p.is_bypass());
    }

    #[test]
    fn systemic_release_is_bypass() {
        let p = PaymentProof::SystemicRelease { nonce: "n1".into() };
        assert!(p.is_bypass());
        assert_eq!(p.amount_in_rail_units(), 0);
        assert!(p.proof_id().starts_with("systemic:"));
    }

    #[test]
    fn solo_proof_is_bypass() {
        let p = PaymentProof::Solo { nonce: "s1".into() };
        assert!(p.is_bypass());
        assert_eq!(p.amount_in_rail_units(), 0);
        assert!(p.proof_id().starts_with("solo:"));
    }

    #[test]
    fn proof_round_trips_json() {
        let proofs = vec![
            PaymentProof::Lightning {
                invoice_id: "i".into(),
                amount_sats: 1,
                settled_at: 2,
            },
            PaymentProof::Evm {
                tx_hash: "0x1".into(),
                block_num: 10,
                amount_wei: 20,
            },
            PaymentProof::SystemicRelease { nonce: "n".into() },
            PaymentProof::Solo { nonce: "s".into() },
        ];
        for proof in &proofs {
            let json = serde_json::to_string(proof).unwrap();
            let back: PaymentProof = serde_json::from_str(&json).unwrap();
            assert_eq!(proof.proof_id(), back.proof_id());
        }
    }
}
