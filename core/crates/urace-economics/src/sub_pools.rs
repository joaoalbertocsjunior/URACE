use crate::pool_shares::ConstitutionalWrapper;
use urace_config::SubPoolConfig;

/// Constitutional-tier split ratio config — requires 66% quorum to change.
/// Values in basis points (10_000 = 100%). Must sum to 10_000.
/// Mirrors the fractions in `SubPoolConfig::default()` (ops=5%, ins=5%, yield=90%).
pub struct SubPoolConstitutionalRatios {
    pub operations_bps: ConstitutionalWrapper<u64>,
    pub insurance_bps: ConstitutionalWrapper<u64>,
    pub yield_bps: ConstitutionalWrapper<u64>,
}

impl Default for SubPoolConstitutionalRatios {
    fn default() -> Self {
        Self {
            operations_bps: ConstitutionalWrapper::new(500),
            insurance_bps: ConstitutionalWrapper::new(500),
            yield_bps: ConstitutionalWrapper::new(9_000),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum SubPool {
    Operations,
    Insurance,
    Yield,
}

#[derive(Debug, Clone, PartialEq)]
pub struct YieldPayoutResult {
    pub paid_from_yield: u64,
    pub paid_from_insurance: u64,
    pub deficit_units: u64,
}

#[derive(Debug)]
pub struct SubPoolRegistry {
    pub operations_units: u64,
    pub insurance_units: u64,
    pub yield_units: u64,
    config: SubPoolConfig,
}

impl SubPoolRegistry {
    pub fn new(config: SubPoolConfig) -> Self {
        Self {
            operations_units: 0,
            insurance_units: 0,
            yield_units: 0,
            config,
        }
    }

    /// Route `amount_units` into sub-pools per configured fractions.
    /// Rounding: yield and insurance use floor(); operations gets any remaining dust.
    pub fn deposit(&mut self, amount_units: u64) {
        let yield_portion = (amount_units as f64 * self.config.yield_fraction).floor() as u64;
        let insurance_portion =
            (amount_units as f64 * self.config.insurance_fraction).floor() as u64;
        let ops_portion = amount_units
            .saturating_sub(yield_portion)
            .saturating_sub(insurance_portion);
        self.yield_units = self.yield_units.saturating_add(yield_portion);
        self.insurance_units = self.insurance_units.saturating_add(insurance_portion);
        self.operations_units = self.operations_units.saturating_add(ops_portion);
    }

    /// Attempt to withdraw `amount_units` from `which`. Returns the amount actually withdrawn
    /// (may be partial if balance is insufficient).
    pub fn withdraw(&mut self, which: SubPool, amount_units: u64) -> u64 {
        match which {
            SubPool::Operations => {
                let taken = amount_units.min(self.operations_units);
                self.operations_units -= taken;
                taken
            }
            SubPool::Insurance => {
                let taken = amount_units.min(self.insurance_units);
                self.insurance_units -= taken;
                taken
            }
            SubPool::Yield => {
                let taken = amount_units.min(self.yield_units);
                self.yield_units -= taken;
                taken
            }
        }
    }

    /// Attempt yield payout: draw from Yield first, then Insurance, then declare deficit.
    /// Never touches Operations.
    pub fn pay_yield(&mut self, amount_units: u64) -> YieldPayoutResult {
        let paid_from_yield = amount_units.min(self.yield_units);
        self.yield_units -= paid_from_yield;
        let remaining = amount_units - paid_from_yield;
        let paid_from_insurance = remaining.min(self.insurance_units);
        self.insurance_units -= paid_from_insurance;
        let deficit_units = remaining - paid_from_insurance;
        YieldPayoutResult {
            paid_from_yield,
            paid_from_insurance,
            deficit_units,
        }
    }

    pub fn total_units(&self) -> u64 {
        self.operations_units
            .saturating_add(self.insurance_units)
            .saturating_add(self.yield_units)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_config::SubPoolConfig;

    fn default_registry() -> SubPoolRegistry {
        SubPoolRegistry::new(SubPoolConfig::default())
    }

    #[test]
    fn deposit_1000_splits_correctly() {
        let mut r = default_registry();
        r.deposit(1_000);
        assert_eq!(r.operations_units, 50);
        assert_eq!(r.insurance_units, 50);
        assert_eq!(r.yield_units, 900);
        assert_eq!(r.total_units(), 1_000);
    }

    #[test]
    fn deposit_7_rounding_ops_gets_dust() {
        let mut r = default_registry();
        r.deposit(7);
        // yield = floor(7 * 0.90) = 6, ins = floor(7 * 0.05) = 0, ops = 7 - 6 - 0 = 1
        assert_eq!(r.yield_units, 6);
        assert_eq!(r.insurance_units, 0);
        assert_eq!(r.operations_units, 1);
    }

    #[test]
    fn pay_yield_from_yield_only() {
        let mut r = default_registry();
        r.deposit(1_000); // yield=900, ins=50, ops=50
        let result = r.pay_yield(500);
        assert_eq!(
            result,
            YieldPayoutResult {
                paid_from_yield: 500,
                paid_from_insurance: 0,
                deficit_units: 0
            }
        );
        assert_eq!(r.yield_units, 400);
        assert_eq!(r.operations_units, 50); // untouched
    }

    #[test]
    fn pay_yield_spillover_to_insurance_then_deficit() {
        let mut r = default_registry();
        r.deposit(1_000); // yield=900, ins=50, ops=50
        let result = r.pay_yield(1_000);
        // yield=900, ins=50 → paid=950, deficit=50
        assert_eq!(
            result,
            YieldPayoutResult {
                paid_from_yield: 900,
                paid_from_insurance: 50,
                deficit_units: 50
            }
        );
        assert_eq!(r.yield_units, 0);
        assert_eq!(r.insurance_units, 0);
        assert_eq!(r.operations_units, 50); // untouched
    }

    #[test]
    fn operations_never_touched_by_yield_path() {
        let mut r = default_registry();
        r.deposit(1_000); // yield=900, ins=50, ops=50
        r.pay_yield(10_000); // exhaust yield and insurance, ops must stay at 50
        assert_eq!(r.operations_units, 50);
    }

    #[test]
    fn sub_pool_ratios_sum_to_10000_bps() {
        let r = SubPoolConstitutionalRatios::default();
        assert_eq!(
            r.operations_bps.get() + r.insurance_bps.get() + r.yield_bps.get(),
            10_000
        );
    }
}
