//! Borrow fee distribution across protocol reserve, relay, bootstrap, and contributors.
//!
//! The contributor slice is computed as the remainder to absorb rounding — no fee units
//! are silently discarded.

/// Result of splitting one borrow fee payment.
#[derive(Debug, Clone, PartialEq)]
pub struct FeeDistribution {
    /// Protocol reserve slice (funds funder floor guarantee and genesis pool top-up).
    pub reserve: u64,
    /// Relay peer incentive.
    pub relay: u64,
    /// Bootstrap introducer reward.
    pub bootstrap: u64,
    /// Contributor equity split (remainder after other slices).
    pub contributor: u64,
}

/// Split `total_fee` into reserve / relay / bootstrap / contributor slices.
///
/// `reserve_rate`, `relay_rate`, and `bootstrap_rate` are fractions in [0, 1].
/// The contributor slice is the remainder so rounding never loses units.
pub fn distribute_borrow_fee(
    total_fee: u64,
    reserve_rate: f64,
    relay_rate: f64,
    bootstrap_rate: f64,
) -> FeeDistribution {
    let reserve = (total_fee as f64 * reserve_rate).floor() as u64;
    let relay = (total_fee as f64 * relay_rate).floor() as u64;
    let bootstrap = (total_fee as f64 * bootstrap_rate).floor() as u64;
    let contributor = total_fee
        .saturating_sub(reserve)
        .saturating_sub(relay)
        .saturating_sub(bootstrap);
    FeeDistribution {
        reserve,
        relay,
        bootstrap,
        contributor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_sum_to_total_fee() {
        let d = distribute_borrow_fee(1_000_000, 0.02, 0.03, 0.01);
        assert_eq!(d.reserve + d.relay + d.bootstrap + d.contributor, 1_000_000);
    }

    #[test]
    fn default_rates_produce_correct_slices() {
        // 2% reserve, 3% relay, 1% bootstrap, 94% contributor
        let d = distribute_borrow_fee(1_000_000, 0.02, 0.03, 0.01);
        assert_eq!(d.reserve, 20_000);
        assert_eq!(d.relay, 30_000);
        assert_eq!(d.bootstrap, 10_000);
        assert_eq!(d.contributor, 940_000);
    }

    #[test]
    fn zero_fee_produces_all_zero_slices() {
        let d = distribute_borrow_fee(0, 0.02, 0.03, 0.01);
        assert_eq!(
            d,
            FeeDistribution {
                reserve: 0,
                relay: 0,
                bootstrap: 0,
                contributor: 0
            }
        );
    }

    #[test]
    fn contributor_absorbs_rounding_remainder() {
        // Use a fee that doesn't divide evenly
        let d = distribute_borrow_fee(100, 0.02, 0.03, 0.01);
        assert_eq!(d.reserve + d.relay + d.bootstrap + d.contributor, 100);
    }
}
