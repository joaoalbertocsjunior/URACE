//! B6 — Lightning ldk-node bulk settlement router.
//!
//! Routes settlement by amount: amounts ≥ `lightning_bulk_threshold_units` go to Lightning;
//! amounts below go to EVM. Lightning routing is behind the `lightning` cargo feature and
//! disabled by default (Lightning dormancy invariant).
//!
//! # Invariants
//! - `lightning` feature must be active for `SettlementRail::Lightning` to be returned.
//! - `BulkSettlementRouter::route()` returns `SettlementRail::Evm` when `lightning` is not
//!   enabled, even if the amount exceeds the threshold — no silent Lightning activation.
//! - Threshold default matches `PegConfig::lightning_bulk_threshold_units` = 100_000_000.

use crate::SettlementRail;

/// Default Lightning bulk settlement threshold: 1 UCR = 100_000_000 base units.
/// Matches `PegConfig::lightning_bulk_threshold_units`.
pub const DEFAULT_BULK_THRESHOLD_UNITS: u64 = 100_000_000;

/// Routes settlement amounts to the appropriate rail.
pub struct BulkSettlementRouter {
    /// Minimum base units for Lightning routing.
    lightning_bulk_threshold_units: u64,
}

impl BulkSettlementRouter {
    pub fn new(lightning_bulk_threshold_units: u64) -> Self {
        Self {
            lightning_bulk_threshold_units,
        }
    }

    /// Create with the default threshold (1 UCR = 100_000_000 units).
    pub fn with_defaults() -> Self {
        Self::new(DEFAULT_BULK_THRESHOLD_UNITS)
    }

    /// Decide which settlement rail to use for `amount_units`.
    ///
    /// Returns `SettlementRail::Lightning` only when both:
    /// 1. `amount_units >= lightning_bulk_threshold_units`, AND
    /// 2. the `lightning` cargo feature is enabled.
    ///
    /// Returns `SettlementRail::Evm` in all other cases.
    pub fn route(&self, amount_units: u64) -> SettlementRail {
        #[cfg(feature = "lightning")]
        if amount_units >= self.lightning_bulk_threshold_units {
            return SettlementRail::Lightning;
        }
        SettlementRail::Evm
    }

    /// Check whether `amount_units` is a bulk settlement (regardless of feature flag).
    pub fn is_bulk(&self, amount_units: u64) -> bool {
        amount_units >= self.lightning_bulk_threshold_units
    }

    pub fn threshold(&self) -> u64 {
        self.lightning_bulk_threshold_units
    }
}

impl Default for BulkSettlementRouter {
    fn default() -> Self {
        Self::with_defaults()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn below_threshold_routes_to_evm() {
        let router = BulkSettlementRouter::with_defaults();
        let rail = router.route(99_999_999); // 1 unit below threshold
        assert_eq!(rail, SettlementRail::Evm);
    }

    #[test]
    fn at_threshold_routes_conditionally() {
        let router = BulkSettlementRouter::with_defaults();
        let rail = router.route(100_000_000); // exactly at threshold
                                              // Without `lightning` feature, stays on EVM.
        #[cfg(not(feature = "lightning"))]
        assert_eq!(
            rail,
            SettlementRail::Evm,
            "without lightning feature, threshold amount stays on EVM"
        );
        #[cfg(feature = "lightning")]
        assert_eq!(
            rail,
            SettlementRail::Lightning,
            "with lightning feature, threshold amount routes to Lightning"
        );
    }

    #[test]
    fn above_threshold_routes_conditionally() {
        let router = BulkSettlementRouter::with_defaults();
        let rail = router.route(500_000_000);
        #[cfg(not(feature = "lightning"))]
        assert_eq!(rail, SettlementRail::Evm);
        #[cfg(feature = "lightning")]
        assert_eq!(rail, SettlementRail::Lightning);
    }

    #[test]
    fn is_bulk_does_not_depend_on_feature_flag() {
        let router = BulkSettlementRouter::with_defaults();
        assert!(!router.is_bulk(99_999_999));
        assert!(router.is_bulk(100_000_000));
        assert!(router.is_bulk(500_000_000));
    }

    #[test]
    fn custom_threshold() {
        let router = BulkSettlementRouter::new(50_000);
        assert!(router.is_bulk(50_000));
        assert!(!router.is_bulk(49_999));
        assert_eq!(router.threshold(), 50_000);
    }

    #[test]
    fn zero_amount_routes_to_evm() {
        let router = BulkSettlementRouter::with_defaults();
        assert_eq!(router.route(0), SettlementRail::Evm);
    }
}
