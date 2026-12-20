//! Bootstrap epoch subsidy for early contributors.
//!
//! During the first `BOOTSTRAP_EPOCH_LENGTH` epochs, each accepted contribution
//! earns a flat `SUBSIDY_PER_CONTRIBUTION_UNITS` paid from the genesis pool.
//! This guarantees early contributors earn real income before borrow volume
//! has accumulated, solving the cold-start problem.
//!
//! Once the bootstrap epoch expires OR the genesis pool is exhausted,
//! contributors earn from borrow revenue only (market mechanics).

/// Flat subsidy per accepted contribution: 0.1 UCR (10 million base units).
pub const SUBSIDY_PER_CONTRIBUTION_UNITS: u64 = 10_000_000;

/// Number of epochs the bootstrap subsidy is active.
pub const BOOTSTRAP_EPOCH_LENGTH: u64 = 500;

#[derive(Debug, Clone)]
pub struct BootstrapConfig {
    pub epoch_length: u64,
    pub subsidy_per_contribution_units: u64,
}

impl Default for BootstrapConfig {
    fn default() -> Self {
        Self {
            epoch_length: BOOTSTRAP_EPOCH_LENGTH,
            subsidy_per_contribution_units: SUBSIDY_PER_CONTRIBUTION_UNITS,
        }
    }
}

/// Tracks genesis pool balance and subsidy disbursements during the bootstrap epoch.
#[derive(Debug)]
pub struct BootstrapSubsidyLedger {
    config: BootstrapConfig,
    genesis_pool_units: u64,
    disbursed_units: u64,
}

impl BootstrapSubsidyLedger {
    pub fn new(genesis_pool_units: u64) -> Self {
        Self { config: BootstrapConfig::default(), genesis_pool_units, disbursed_units: 0 }
    }

    pub fn with_config(genesis_pool_units: u64, config: BootstrapConfig) -> Self {
        Self { config, genesis_pool_units, disbursed_units: 0 }
    }

    /// Whether the bootstrap subsidy is still active at `current_epoch`.
    pub fn is_active(&self, current_epoch: u64) -> bool {
        current_epoch < self.config.epoch_length
    }

    /// Remaining genesis pool balance available for subsidies.
    pub fn remaining_genesis_pool(&self) -> u64 {
        self.genesis_pool_units.saturating_sub(self.disbursed_units)
    }

    /// Claim one subsidy for a single accepted contribution.
    ///
    /// Fails if the bootstrap epoch has expired or the genesis pool is exhausted.
    pub fn claim_subsidy(&mut self, current_epoch: u64) -> Result<u64, SubsidyError> {
        if !self.is_active(current_epoch) {
            return Err(SubsidyError::EpochExpired {
                current_epoch,
                epoch_length: self.config.epoch_length,
            });
        }
        let amount = self.config.subsidy_per_contribution_units;
        let remaining = self.remaining_genesis_pool();
        if amount > remaining {
            return Err(SubsidyError::GenesisPoolExhausted {
                requested: amount,
                remaining,
            });
        }
        self.disbursed_units = self.disbursed_units.saturating_add(amount);
        Ok(amount)
    }

    pub fn total_disbursed(&self) -> u64 {
        self.disbursed_units
    }
}

#[derive(Debug, PartialEq)]
pub enum SubsidyError {
    EpochExpired { current_epoch: u64, epoch_length: u64 },
    GenesisPoolExhausted { requested: u64, remaining: u64 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_within_epoch_and_budget_succeeds() {
        let mut ledger = BootstrapSubsidyLedger::new(100_000_000);
        let paid = ledger.claim_subsidy(0).unwrap();
        assert_eq!(paid, SUBSIDY_PER_CONTRIBUTION_UNITS);
        assert_eq!(ledger.total_disbursed(), SUBSIDY_PER_CONTRIBUTION_UNITS);
    }

    #[test]
    fn claim_at_epoch_boundary_fails() {
        let mut ledger = BootstrapSubsidyLedger::new(100_000_000);
        let err = ledger.claim_subsidy(BOOTSTRAP_EPOCH_LENGTH).unwrap_err();
        assert!(matches!(err, SubsidyError::EpochExpired { .. }));
    }

    #[test]
    fn claim_after_epoch_fails() {
        let mut ledger = BootstrapSubsidyLedger::new(100_000_000);
        let err = ledger.claim_subsidy(BOOTSTRAP_EPOCH_LENGTH + 1).unwrap_err();
        assert!(matches!(err, SubsidyError::EpochExpired { .. }));
    }

    #[test]
    fn genesis_pool_exhausted_blocks_further_claims() {
        let mut ledger =
            BootstrapSubsidyLedger::new(SUBSIDY_PER_CONTRIBUTION_UNITS); // exactly one claim
        ledger.claim_subsidy(0).unwrap();
        let err = ledger.claim_subsidy(1).unwrap_err();
        assert!(matches!(err, SubsidyError::GenesisPoolExhausted { .. }));
    }

    #[test]
    fn remaining_pool_tracks_disbursements() {
        let mut ledger = BootstrapSubsidyLedger::new(50_000_000);
        ledger.claim_subsidy(0).unwrap();
        assert_eq!(
            ledger.remaining_genesis_pool(),
            50_000_000 - SUBSIDY_PER_CONTRIBUTION_UNITS
        );
    }

    #[test]
    fn custom_config_respected() {
        let cfg = BootstrapConfig { epoch_length: 10, subsidy_per_contribution_units: 500 };
        let mut ledger = BootstrapSubsidyLedger::with_config(10_000, cfg);
        assert!(ledger.is_active(9));
        assert!(!ledger.is_active(10));
        let paid = ledger.claim_subsidy(5).unwrap();
        assert_eq!(paid, 500);
    }
}
