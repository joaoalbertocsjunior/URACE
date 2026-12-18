//! Funding source model for economic pool management.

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
}
