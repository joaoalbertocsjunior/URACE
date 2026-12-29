//! Oracle traits and no-op implementations for payment verification and pool balance.
//!
//! These traits decouple `LoopContext` from concrete oracle implementations so
//! operators can inject real-network backends without changing the runtime loop.

use urace_settlement::PaymentProof;

/// Verifies that a `PaymentProof` covers the expected UCR amount at the given peg rate.
pub trait PaymentProofVerifier: Send + Sync {
    fn verify(&self, proof: &PaymentProof, expected_ucr_units: u64, peg_rate: u64) -> bool;
}

/// Reads live pool balance and outstanding UCR from an external source.
pub trait PoolBalanceOracle: Send + Sync {
    fn pool_balance_units(&self) -> u64;
    fn outstanding_ucr_units(&self) -> u64;
    fn backing_ratio(&self, peg_rate: u64) -> f64 {
        let pool = self.pool_balance_units();
        let outstanding = self.outstanding_ucr_units();
        if outstanding == 0 {
            return f64::INFINITY;
        }
        (pool as f64 * peg_rate as f64) / outstanding as f64
    }
}

// ── No-op implementations for testing ────────────────────────────────────────

/// Passes bypass proofs unconditionally; rejects all real-rail proofs.
pub struct NoopPaymentProofVerifier;

impl PaymentProofVerifier for NoopPaymentProofVerifier {
    fn verify(&self, proof: &PaymentProof, _expected_ucr_units: u64, _peg_rate: u64) -> bool {
        proof.is_bypass()
    }
}

/// Returns fixed balance and outstanding values supplied at construction.
pub struct ConstantPoolBalanceOracle {
    pub balance: u64,
    pub outstanding: u64,
}

impl PoolBalanceOracle for ConstantPoolBalanceOracle {
    fn pool_balance_units(&self) -> u64 {
        self.balance
    }
    fn outstanding_ucr_units(&self) -> u64 {
        self.outstanding
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noop_verifier_passes_bypass_proofs() {
        let v = NoopPaymentProofVerifier;
        let bypass = PaymentProof::Solo {
            nonce: "test".into(),
        };
        assert!(v.verify(&bypass, 1000, 1));

        let systemic = PaymentProof::SystemicRelease { nonce: "n".into() };
        assert!(v.verify(&systemic, 500, 2));
    }

    #[test]
    fn noop_verifier_rejects_real_rail_proofs() {
        let v = NoopPaymentProofVerifier;
        let ln = PaymentProof::Lightning {
            invoice_id: "inv-1".into(),
            amount_sats: 100,
            settled_at: 1_000_000,
        };
        assert!(!v.verify(&ln, 100, 1));

        let evm = PaymentProof::Evm {
            tx_hash: "0xabc".into(),
            block_num: 42,
            amount_wei: 500,
        };
        assert!(!v.verify(&evm, 500, 1));
    }

    #[test]
    fn constant_oracle_backing_ratio_correct() {
        let oracle = ConstantPoolBalanceOracle {
            balance: 200,
            outstanding: 100,
        };
        // peg_rate=1: ratio = (200 * 1) / 100 = 2.0
        assert!((oracle.backing_ratio(1) - 2.0).abs() < 1e-9);
        // peg_rate=2: ratio = (200 * 2) / 100 = 4.0
        assert!((oracle.backing_ratio(2) - 4.0).abs() < 1e-9);
    }

    #[test]
    fn constant_oracle_zero_outstanding_returns_infinity() {
        let oracle = ConstantPoolBalanceOracle {
            balance: 1000,
            outstanding: 0,
        };
        assert_eq!(oracle.backing_ratio(1), f64::INFINITY);
    }

    #[test]
    fn constant_oracle_zero_balance_returns_zero() {
        let oracle = ConstantPoolBalanceOracle {
            balance: 0,
            outstanding: 100,
        };
        assert!((oracle.backing_ratio(1) - 0.0).abs() < 1e-9);
    }
}
