//! On-chain reserve oracle — reads the live (cold + hot) USDC balance that
//! backs outstanding UCR entitlements.
//!
//! Live oracles let `FundingRegistry::check_backing_invariant` reject subsidy
//! claims when the on-chain reserve has collapsed, even though internal
//! bookkeeping still reports a healthy pool balance.

/// Reads the live total reserve (cold + hot USDC) backing outstanding UCR.
///
/// Values are returned in USDC micro-units (1e-6 USDC). Implementations are
/// expected to be fast and non-blocking from the caller's perspective — any
/// RPC fan-out should be budgeted inside the implementation.
pub trait ReserveOracle: Send + Sync {
    /// Returns `(cold_balance, hot_balance)` in USDC micro-units.
    fn query_reserves(&self) -> Result<(u128, u128), ReserveOracleError>;
}

#[derive(Debug, thiserror::Error)]
pub enum ReserveOracleError {
    #[error("rpc failure: {0}")]
    Rpc(String),
    #[error("timeout")]
    Timeout,
}

/// Fallback oracle used when no live adapter is wired — returns a fixed
/// cold/hot pair sourced from internal bookkeeping. Preserves today's
/// behaviour so callers that haven't opted in to live reserves stay on the
/// old path.
pub struct BookkeepingReserveOracle {
    pub cold_balance: u128,
    pub hot_balance: u128,
}

impl BookkeepingReserveOracle {
    pub fn new(cold_balance: u128, hot_balance: u128) -> Self {
        Self {
            cold_balance,
            hot_balance,
        }
    }
}

impl ReserveOracle for BookkeepingReserveOracle {
    fn query_reserves(&self) -> Result<(u128, u128), ReserveOracleError> {
        Ok((self.cold_balance, self.hot_balance))
    }
}
