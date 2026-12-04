//! Olas (Autonolas) settlement adapter — Tier 3 optional.
//! Feature flag: `olas`
//!
//! License note: Olas is LGPL-3.0 — integrate via adapter boundary ONLY.
//! Never statically embed Olas code in kernel crates.

use rust_decimal::Decimal;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SettlementAdapterError {
    #[error("settlement adapter not enabled")]
    NotEnabled,
    #[error("on-chain settlement failed: {0}")]
    OnChainFailed(String),
    #[error("insufficient balance: required {required}, available {available}")]
    InsufficientBalance { required: String, available: String },
}

/// On-chain settlement adapter for external rails such as Olas/Autonolas.
pub trait ExternalSettlementAdapter: Send + Sync {
    /// Settle `amount_ucr` from `from_peer` to `to_peer`. Returns transaction ID.
    fn settle(
        &self,
        from_peer: &str,
        to_peer: &str,
        amount_ucr: Decimal,
        reference_id: &str,
    ) -> Result<String, SettlementAdapterError>;
    /// Query the on-chain balance for a peer.
    fn query_balance(&self, peer_id: &str) -> Result<Decimal, SettlementAdapterError>;
}

/// No-op implementation — returns `NotEnabled` for all calls.
pub struct NoOpSettlementAdapter;

impl ExternalSettlementAdapter for NoOpSettlementAdapter {
    fn settle(
        &self,
        _from_peer: &str,
        _to_peer: &str,
        _amount_ucr: Decimal,
        _reference_id: &str,
    ) -> Result<String, SettlementAdapterError> {
        Err(SettlementAdapterError::NotEnabled)
    }
    fn query_balance(&self, _peer_id: &str) -> Result<Decimal, SettlementAdapterError> {
        Err(SettlementAdapterError::NotEnabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;

    #[test]
    fn no_op_settlement_returns_not_enabled() {
        let adapter = NoOpSettlementAdapter;
        assert!(matches!(
            adapter.settle("peer-a", "peer-b", Decimal::new(100, 0), "ref-1"),
            Err(SettlementAdapterError::NotEnabled)
        ));
        assert!(matches!(
            adapter.query_balance("peer-a"),
            Err(SettlementAdapterError::NotEnabled)
        ));
    }
}
