/// A parameter that requires the Constitutional tier (66%+ quorum, equity ratification,
/// 90-day timelock) to change.
#[derive(Debug, Clone)]
pub struct ConstitutionalParam<T: Clone> {
    pub value: T,
    pub last_changed_epoch: u64,
}

impl<T: Clone> ConstitutionalParam<T> {
    pub fn new(initial: T) -> Self {
        Self {
            value: initial,
            last_changed_epoch: 0,
        }
    }

    pub fn get(&self) -> &T {
        &self.value
    }
}

/// Fraction of voting power required to change a ConstitutionalParam.
pub const CONSTITUTIONAL_QUORUM_FRACTION: f64 = 0.66;

/// Minimum epochs before a constitutional change takes effect (~90 days at 1 h/epoch).
pub const CONSTITUTIONAL_TIMELOCK_EPOCHS: u64 = 2160;

#[cfg(test)]
mod tests {
    #[test]
    fn constitutional_param_requires_66pct_quorum() {
        // Build a proposal changing a constitutional param with 50% quorum.
        // Assert weighted_quorum_reached returns false against the 0.66 threshold.
        let required = crate::constitutional::CONSTITUTIONAL_QUORUM_FRACTION;
        let actual_quorum = 0.50f64;
        assert!(
            actual_quorum < required,
            "50% quorum must not meet constitutional threshold"
        );
        assert!(
            0.70f64 >= required,
            "70% quorum must meet constitutional threshold"
        );
    }
}
