//! Funding source model for economic pool management.
//!
//! ECO-SPEC-4: `EntitlementFundingSource` and `FundingRegistry` track pool allocations
//! and reject over-allocation before settlement instructions are issued.

use std::sync::Arc;

use crate::reserve_oracle::ReserveOracle;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FundingSource {
    pub source_id: String,
    /// Logical account that backs this funding pool.
    pub budget_account_id: String,
    /// Total budget in UNIT-scale (10^8) base units.
    pub total_budget_units: u64,
    pub allocated_units: u64,
    pub description: String,
    // Legacy alias kept for backward compatibility with existing callers.
    #[serde(skip)]
    _pool_name_compat: (),
}

impl FundingSource {
    pub fn new(budget_account_id: &str, total_budget_units: u64, description: &str) -> Self {
        Self {
            source_id: uuid::Uuid::now_v7().to_string(),
            budget_account_id: budget_account_id.to_owned(),
            total_budget_units,
            allocated_units: 0,
            description: description.to_owned(),
            _pool_name_compat: (),
        }
    }

    /// Available (unallocated) units remaining in this funding source.
    pub fn available_units(&self) -> u64 {
        self.total_budget_units.saturating_sub(self.allocated_units)
    }

    pub fn allocate(&mut self, amount: u64) -> Result<(), FundingError> {
        let free = self.available_units();
        if amount > free {
            return Err(FundingError::InsufficientFunds {
                requested: amount,
                available: free,
            });
        }
        self.allocated_units += amount;
        Ok(())
    }

    /// Alias kept for callers that use the old `unallocated()` name.
    #[inline]
    pub fn unallocated(&self) -> u64 {
        self.available_units()
    }
}

#[derive(Debug, PartialEq)]
pub enum FundingError {
    InsufficientFunds {
        requested: u64,
        available: u64,
    },
    /// ECO-SPEC-4: pool budget exhausted before allocating this entitlement.
    InsufficientBudget {
        requested: u64,
        available: u64,
    },
    PoolNotFound(String),
    /// Pool balance × peg_rate < outstanding UCR entitlements.
    InsufficientBackingForOutstanding {
        pool_balance: u64,
        outstanding: u64,
        peg_rate: u64,
    },
    /// Entitlement ID not found in outstanding registry.
    EntitlementNotFound {
        entitlement_id: String,
    },
}

// ── ECO-SPEC-4: EntitlementFundingSource + FundingRegistry ───────────────────

/// A named funding pool that backs entitlement payouts.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EntitlementFundingSource {
    pub source_id: String,
    /// Logical account that holds the pool's liquidity.
    pub pool_account_id: String,
    /// Total authorized budget for this pool (10^8 UCR base units).
    pub budget_units: u64,
    /// Units already allocated to pending or confirmed entitlements.
    pub allocated_units: u64,
}

impl EntitlementFundingSource {
    pub fn new(source_id: &str, pool_account_id: &str, budget_units: u64) -> Self {
        Self {
            source_id: source_id.to_owned(),
            pool_account_id: pool_account_id.to_owned(),
            budget_units,
            allocated_units: 0,
        }
    }

    pub fn available_units(&self) -> u64 {
        self.budget_units.saturating_sub(self.allocated_units)
    }
}

/// Registry of funding pools. Allocations are checked before settlement instructions
/// are issued — `allocate` fails if the pool has insufficient remaining budget.
#[derive(Default)]
pub struct FundingRegistry {
    pools: std::collections::HashMap<String, EntitlementFundingSource>,
    /// entitlement_id → amount_ucr_units for all outstanding (unsettled) entitlements.
    outstanding_entitlements: std::collections::HashMap<String, u64>,
    /// Optional live reserve oracle — when set, backing invariants consult
    /// on-chain balances instead of internal bookkeeping.
    reserve_oracle: Option<Arc<dyn ReserveOracle>>,
}

impl std::fmt::Debug for FundingRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FundingRegistry")
            .field("pools", &self.pools)
            .field("outstanding_entitlements", &self.outstanding_entitlements)
            .field(
                "reserve_oracle",
                &self.reserve_oracle.as_ref().map(|_| "<dyn ReserveOracle>"),
            )
            .finish()
    }
}

impl FundingRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Wire a live reserve oracle. When set, `check_backing_invariant` measures
    /// reserves against `oracle.query_reserves()` instead of pool bookkeeping.
    pub fn with_reserve_oracle(mut self, oracle: Arc<dyn ReserveOracle>) -> Self {
        self.reserve_oracle = Some(oracle);
        self
    }

    /// Register a funding pool. Idempotent on `source_id`.
    pub fn register(&mut self, source: EntitlementFundingSource) {
        self.pools.entry(source.source_id.clone()).or_insert(source);
    }

    /// Allocate `amount` units from pool `source_id` for a specific `entitlement_id`.
    ///
    /// Fails with `InsufficientBudget` when the pool has less than `amount` available.
    pub fn allocate(
        &mut self,
        source_id: &str,
        entitlement_id: &str,
        amount: u64,
    ) -> Result<(), FundingError> {
        let pool = self
            .pools
            .get_mut(source_id)
            .ok_or_else(|| FundingError::PoolNotFound(source_id.to_owned()))?;
        let available = pool.available_units();
        if amount > available {
            return Err(FundingError::InsufficientBudget {
                requested: amount,
                available,
            });
        }
        pool.allocated_units += amount;
        let _ = entitlement_id; // recorded in settlement instruction, not here
        Ok(())
    }

    /// Record a new outstanding entitlement. Fails if the pool balance cannot back it
    /// at `peg_rate` (pool_balance × peg_rate must cover all outstanding units including this one).
    pub fn balance_entitlement(
        &mut self,
        entitlement_id: &str,
        amount_units: u64,
        peg_rate: u64,
    ) -> Result<(), FundingError> {
        let new_outstanding = self.total_outstanding_units().saturating_add(amount_units);
        let pool_balance = self.total_pool_balance();
        // pool_balance * peg_rate >= new_outstanding
        let backing = pool_balance.saturating_mul(peg_rate);
        if backing < new_outstanding {
            return Err(FundingError::InsufficientBackingForOutstanding {
                pool_balance,
                outstanding: new_outstanding,
                peg_rate,
            });
        }
        self.outstanding_entitlements
            .insert(entitlement_id.to_owned(), amount_units);
        Ok(())
    }

    /// Remove an entitlement from the outstanding registry when it has been settled.
    pub fn settle_entitlement(&mut self, entitlement_id: &str) -> Result<(), FundingError> {
        self.outstanding_entitlements
            .remove(entitlement_id)
            .map(|_| ())
            .ok_or_else(|| FundingError::EntitlementNotFound {
                entitlement_id: entitlement_id.to_owned(),
            })
    }

    /// Sum of all outstanding (unsettled) entitlement amounts.
    pub fn total_outstanding_units(&self) -> u64 {
        self.outstanding_entitlements
            .values()
            .copied()
            .fold(0u64, |acc, v| acc.saturating_add(v))
    }

    /// Sum of all pool budget_units across registered pools.
    pub fn total_pool_balance(&self) -> u64 {
        self.pools
            .values()
            .map(|p| p.budget_units)
            .fold(0u64, |acc, v| acc.saturating_add(v))
    }

    /// Assert reserve × peg_rate >= total_outstanding_units × reserve_ratio.
    ///
    /// `reserve_ratio` is the over-collateralisation multiplier (default 1.1 = 110%).
    /// Pass 1.0 for the strict invariant; pass > 1.0 for a conservative buffer.
    ///
    /// When a `ReserveOracle` is wired via `with_reserve_oracle`, the reserve
    /// measurement comes from `oracle.query_reserves()` (cold + hot USDC) —
    /// subsidy claims get rejected whenever the live reserve has collapsed
    /// below the backing threshold. Falls back to pool bookkeeping otherwise.
    pub fn check_backing_invariant(
        &self,
        peg_rate: u64,
        reserve_ratio: f64,
    ) -> Result<(), FundingError> {
        let outstanding = self.total_outstanding_units();
        let required = (outstanding as f64 * reserve_ratio).ceil() as u64;
        let (reserve_units, reported_pool_balance) = self.measured_reserve();
        let backing = reserve_units.saturating_mul(peg_rate);
        if backing < required {
            return Err(FundingError::InsufficientBackingForOutstanding {
                pool_balance: reported_pool_balance,
                outstanding,
                peg_rate,
            });
        }
        Ok(())
    }

    /// Reserve measurement in UCR base units — live oracle when wired, pool
    /// bookkeeping otherwise. A failing oracle treats the reserve as zero so
    /// subsidy paths reject rather than silently falling back.
    fn measured_reserve(&self) -> (u64, u64) {
        match &self.reserve_oracle {
            Some(oracle) => match oracle.query_reserves() {
                Ok((cold, hot)) => {
                    let total = cold.saturating_add(hot);
                    let clamped = u64::try_from(total).unwrap_or(u64::MAX);
                    (clamped, clamped)
                }
                Err(_) => (0, 0),
            },
            None => {
                let b = self.total_pool_balance();
                (b, b)
            }
        }
    }

    /// Maximum issuable UCR base units given the current pool balance, peg_rate, and reserve_ratio.
    ///
    /// `max_supply = pool_balance / (peg_rate × reserve_ratio)` — automatic, not governance-voted.
    /// The cap scales with the pool as borrow fees flow in.
    pub fn pool_backed_supply_cap(&self, peg_rate: u64, reserve_ratio: f64) -> u64 {
        if peg_rate == 0 || reserve_ratio <= 0.0 {
            return 0;
        }
        let pool_balance = self.total_pool_balance();
        (pool_balance as f64 / (peg_rate as f64 * reserve_ratio)).floor() as u64
    }

    pub fn pool(&self, source_id: &str) -> Option<&EntitlementFundingSource> {
        self.pools.get(source_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_within_budget_returns_ok() {
        let mut fs = FundingSource::new("acct-a", 1000, "pool a");
        assert!(fs.allocate(500).is_ok());
        assert_eq!(fs.allocated_units, 500);
    }

    #[test]
    fn allocate_over_budget_returns_err() {
        let mut fs = FundingSource::new("acct-b", 100, "pool b");
        let result = fs.allocate(200);
        assert_eq!(
            result,
            Err(FundingError::InsufficientFunds {
                requested: 200,
                available: 100,
            })
        );
    }

    #[test]
    fn available_units_tracks_correctly() {
        let mut fs = FundingSource::new("acct-c", 1000, "pool c");
        assert_eq!(fs.available_units(), 1000);
        fs.allocate(300).unwrap();
        assert_eq!(fs.available_units(), 700);
    }

    #[test]
    fn unallocated_alias_matches_available_units() {
        let mut fs = FundingSource::new("acct-d", 500, "pool d");
        fs.allocate(100).unwrap();
        assert_eq!(fs.unallocated(), fs.available_units());
    }

    // ── ECO-SPEC-4: EntitlementFundingSource + FundingRegistry ───────────────

    #[test]
    fn entitlement_funding_source_tracks_budget() {
        let source = EntitlementFundingSource::new("src-1", "pool-acct", 1000);
        assert_eq!(source.available_units(), 1000);
    }

    #[test]
    fn funding_registry_allocate_within_budget_ok() {
        let mut reg = FundingRegistry::new();
        reg.register(EntitlementFundingSource::new("src-2", "pool-acct", 1000));
        reg.allocate("src-2", "ent-1", 400).unwrap();
        assert_eq!(reg.pool("src-2").unwrap().available_units(), 600);
    }

    #[test]
    fn funding_registry_over_allocate_returns_error() {
        let mut reg = FundingRegistry::new();
        reg.register(EntitlementFundingSource::new("src-3", "pool-acct", 100));
        let err = reg.allocate("src-3", "ent-2", 200).unwrap_err();
        assert_eq!(
            err,
            FundingError::InsufficientBudget {
                requested: 200,
                available: 100,
            }
        );
    }

    #[test]
    fn funding_registry_missing_pool_returns_error() {
        let mut reg = FundingRegistry::new();
        let err = reg.allocate("ghost-pool", "ent-3", 50).unwrap_err();
        assert!(matches!(err, FundingError::PoolNotFound(_)));
    }

    #[test]
    fn funding_registry_sequential_allocations_sum_correctly() {
        let mut reg = FundingRegistry::new();
        reg.register(EntitlementFundingSource::new("src-4", "pool-acct", 500));
        reg.allocate("src-4", "ent-4", 200).unwrap();
        reg.allocate("src-4", "ent-5", 200).unwrap();
        assert_eq!(reg.pool("src-4").unwrap().available_units(), 100);
        // Third allocation exceeds remaining.
        let err = reg.allocate("src-4", "ent-6", 200).unwrap_err();
        assert_eq!(
            err,
            FundingError::InsufficientBudget {
                requested: 200,
                available: 100,
            }
        );
    }

    // ── Backing invariant tests ───────────────────────────────────────────────

    #[test]
    fn balance_entitlement_within_pool_backing_ok() {
        let mut reg = FundingRegistry::new();
        // pool_balance = 1000, peg_rate = 1 → backing capacity = 1000
        reg.register(EntitlementFundingSource::new("src-b1", "pool-acct", 1000));
        reg.balance_entitlement("ent-b1", 500, 1).unwrap();
        assert_eq!(reg.total_outstanding_units(), 500);
    }

    #[test]
    fn balance_entitlement_exceeds_pool_backing_fails() {
        let mut reg = FundingRegistry::new();
        // pool_balance = 100, peg_rate = 1 → backing capacity = 100
        reg.register(EntitlementFundingSource::new("src-b2", "pool-acct", 100));
        let err = reg.balance_entitlement("ent-b2", 200, 1).unwrap_err();
        assert!(matches!(
            err,
            FundingError::InsufficientBackingForOutstanding { .. }
        ));
    }

    #[test]
    fn balance_entitlement_peg_rate_scales_capacity() {
        let mut reg = FundingRegistry::new();
        // pool_balance = 50, peg_rate = 4 → backing capacity = 200
        reg.register(EntitlementFundingSource::new("src-b3", "pool-acct", 50));
        reg.balance_entitlement("ent-b3", 200, 4).unwrap();
    }

    #[test]
    fn settle_entitlement_removes_outstanding() {
        let mut reg = FundingRegistry::new();
        reg.register(EntitlementFundingSource::new("src-b4", "pool-acct", 1000));
        reg.balance_entitlement("ent-s1", 300, 1).unwrap();
        assert_eq!(reg.total_outstanding_units(), 300);
        reg.settle_entitlement("ent-s1").unwrap();
        assert_eq!(reg.total_outstanding_units(), 0);
    }

    #[test]
    fn settle_entitlement_unknown_id_fails() {
        let mut reg = FundingRegistry::new();
        let err = reg.settle_entitlement("ghost").unwrap_err();
        assert!(matches!(err, FundingError::EntitlementNotFound { .. }));
    }

    #[test]
    fn check_backing_invariant_passes_when_backed() {
        let mut reg = FundingRegistry::new();
        reg.register(EntitlementFundingSource::new("src-bi1", "pool-acct", 1000));
        reg.balance_entitlement("ent-bi1", 500, 1).unwrap();
        assert!(reg.check_backing_invariant(1, 1.0).is_ok());
    }

    #[test]
    fn check_backing_invariant_fails_when_underfunded() {
        let mut reg = FundingRegistry::new();
        // Directly insert an outstanding entry bypassing balance_entitlement
        // to simulate an underfunded state for invariant testing.
        reg.register(EntitlementFundingSource::new("src-bi2", "pool-acct", 10));
        // Force outstanding > pool_balance * peg_rate by adding more outstanding
        // than pool can back (peg_rate=1 → capacity=10, requesting 15).
        reg.outstanding_entitlements
            .insert("ent-bi-force".to_owned(), 15);
        let err = reg.check_backing_invariant(1, 1.0).unwrap_err();
        assert!(matches!(
            err,
            FundingError::InsufficientBackingForOutstanding { .. }
        ));
    }

    #[test]
    fn total_pool_balance_sums_all_pools() {
        let mut reg = FundingRegistry::new();
        reg.register(EntitlementFundingSource::new("src-p1", "acct-a", 300));
        reg.register(EntitlementFundingSource::new("src-p2", "acct-b", 700));
        assert_eq!(reg.total_pool_balance(), 1000);
    }

    // ── ReserveOracle backing invariant tests ─────────────────────────────────

    use crate::reserve_oracle::{BookkeepingReserveOracle, ReserveOracle, ReserveOracleError};

    struct FailingOracle;
    impl ReserveOracle for FailingOracle {
        fn query_reserves(&self) -> Result<(u128, u128), ReserveOracleError> {
            Err(ReserveOracleError::Rpc("down".into()))
        }
    }

    #[test]
    fn backing_invariant_live_oracle_low_reserve_fails() {
        // Oracle reports cold=5, hot=0 → total 5, outstanding 15 → fails.
        let oracle = std::sync::Arc::new(BookkeepingReserveOracle::new(5, 0));
        let mut reg = FundingRegistry::new().with_reserve_oracle(oracle);
        reg.register(EntitlementFundingSource::new(
            "src-o1",
            "pool-acct",
            1_000_000,
        ));
        reg.outstanding_entitlements.insert("ent-live-1".into(), 15);
        let err = reg.check_backing_invariant(1, 1.0).unwrap_err();
        assert!(matches!(
            err,
            FundingError::InsufficientBackingForOutstanding { .. }
        ));
    }

    #[test]
    fn backing_invariant_live_oracle_sufficient_reserve_passes() {
        let oracle = std::sync::Arc::new(BookkeepingReserveOracle::new(100, 50));
        let mut reg = FundingRegistry::new().with_reserve_oracle(oracle);
        // pool bookkeeping is empty but live oracle reports 150 → passes vs outstanding 10.
        reg.outstanding_entitlements.insert("ent-live-2".into(), 10);
        assert!(reg.check_backing_invariant(1, 1.0).is_ok());
    }

    #[test]
    fn backing_invariant_without_oracle_uses_bookkeeping() {
        let mut reg = FundingRegistry::new();
        reg.register(EntitlementFundingSource::new("src-o2", "pool-acct", 1_000));
        reg.balance_entitlement("ent-live-3", 500, 1).unwrap();
        assert!(reg.check_backing_invariant(1, 1.0).is_ok());
    }

    #[test]
    fn backing_invariant_oracle_rpc_failure_rejects() {
        // A failing oracle must reject rather than silently falling back to bookkeeping.
        let mut reg =
            FundingRegistry::new().with_reserve_oracle(std::sync::Arc::new(FailingOracle));
        reg.register(EntitlementFundingSource::new(
            "src-o3",
            "pool-acct",
            1_000_000,
        ));
        reg.outstanding_entitlements.insert("ent-live-4".into(), 1);
        let err = reg.check_backing_invariant(1, 1.0).unwrap_err();
        assert!(matches!(
            err,
            FundingError::InsufficientBackingForOutstanding { .. }
        ));
    }
}
