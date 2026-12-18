//! Funding source model for economic pool management.
//!
//! ECO-SPEC-4: `EntitlementFundingSource` and `FundingRegistry` track pool allocations
//! and reject over-allocation before settlement instructions are issued.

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
    InsufficientFunds { requested: u64, available: u64 },
    /// ECO-SPEC-4: pool budget exhausted before allocating this entitlement.
    InsufficientBudget { requested: u64, available: u64 },
    PoolNotFound(String),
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
#[derive(Debug, Default)]
pub struct FundingRegistry {
    pools: std::collections::HashMap<String, EntitlementFundingSource>,
}

impl FundingRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a funding pool. Idempotent on `source_id`.
    pub fn register(&mut self, source: EntitlementFundingSource) {
        self.pools
            .entry(source.source_id.clone())
            .or_insert(source);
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
}
