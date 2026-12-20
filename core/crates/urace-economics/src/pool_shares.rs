//! Pool equity share model for network funders.
//!
//! Funders deposit principal, receive shares priced at `pool_value / total_shares`.
//! Each share earns a floor APY guarantee (genesis: 10%, standard: 5%) on the
//! invested principal, plus uncapped upside proportional to borrow volume.
//!
//! Concentration protection comes from epoch-indexed share pricing — later investors
//! pay the market price, not from reducing their floor rate. The floor guarantee
//! applies to the full invested principal regardless of ownership percentage.
//!
//! Redemption is gated: the pool must retain a solvency buffer after payout.
//! If the reserve cannot cover all simultaneous floor claims, the deficit accrues
//! as protocol debt — the obligation is never eliminated, only deferred.

/// Genesis founding investor floor APY: 10%. Permanent.
pub const GENESIS_FLOOR_APY_BPS: u64 = 1_000;
/// Standard investor floor APY: 5%. Permanent.
pub const STANDARD_FLOOR_APY_BPS: u64 = 500;
/// Assumed epochs per year (1 epoch = 1 hour).
pub const EPOCHS_PER_YEAR: u64 = 8_760;

#[derive(Debug, Clone, PartialEq)]
pub struct PoolShare {
    pub share_id: String,
    pub investor_id: String,
    /// Number of shares owned (share_price units at issuance).
    pub shares: u64,
    /// Principal deposited in UCR base units.
    pub invested_units: u64,
    /// Floor guarantee rate in basis points (1000 = 10%, 500 = 5%).
    pub floor_apy_bps: u64,
    pub issued_epoch: u64,
}

#[derive(Debug, Default)]
pub struct PoolShareRegistry {
    shares: Vec<PoolShare>,
    total_shares: u64,
    /// Protocol debt: accrued floor yield that could not be paid from reserve.
    pub protocol_debt_units: u64,
}

impl PoolShareRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn total_shares(&self) -> u64 {
        self.total_shares
    }

    /// Current share price: pool_value / total_shares.
    ///
    /// Returns 1 when pool has no value yet (bootstrap period) so early investors
    /// always get at least 1:1 shares regardless of pool accumulation state.
    pub fn share_price(&self, pool_value: u64) -> u64 {
        if self.total_shares == 0 || pool_value == 0 {
            return 1;
        }
        (pool_value / self.total_shares).max(1)
    }

    /// Issue shares to an investor. Shares = principal / share_price.
    ///
    /// Genesis investors receive `GENESIS_FLOOR_APY_BPS`; all others `STANDARD_FLOOR_APY_BPS`.
    pub fn issue_shares(
        &mut self,
        investor_id: &str,
        principal_units: u64,
        is_genesis: bool,
        current_epoch: u64,
        pool_value: u64,
    ) -> Result<PoolShare, ShareError> {
        if principal_units == 0 {
            return Err(ShareError::ZeroPrincipal);
        }
        let price = self.share_price(pool_value);
        let new_shares = principal_units / price;
        if new_shares == 0 {
            return Err(ShareError::PrincipalBelowSharePrice);
        }
        let floor_apy_bps =
            if is_genesis { GENESIS_FLOOR_APY_BPS } else { STANDARD_FLOOR_APY_BPS };
        let share = PoolShare {
            share_id: uuid::Uuid::now_v7().to_string(),
            investor_id: investor_id.to_owned(),
            shares: new_shares,
            invested_units: principal_units,
            floor_apy_bps,
            issued_epoch: current_epoch,
        };
        self.shares.push(share.clone());
        self.total_shares = self.total_shares.saturating_add(new_shares);
        Ok(share)
    }

    /// Total shares held by a specific investor.
    pub fn investor_shares(&self, investor_id: &str) -> u64 {
        self.shares
            .iter()
            .filter(|s| s.investor_id == investor_id)
            .map(|s| s.shares)
            .sum()
    }

    /// Ownership in basis points (10000 = 100%).
    pub fn ownership_bps(&self, investor_id: &str) -> u64 {
        if self.total_shares == 0 {
            return 0;
        }
        self.investor_shares(investor_id)
            .saturating_mul(10_000)
            .saturating_div(self.total_shares)
    }

    /// Accrued floor yield for an investor over `epochs_elapsed`.
    ///
    /// Floor yield = invested_units × floor_apy_bps/10000 × epochs/year.
    /// Applies to the full invested principal — concentration protection is handled
    /// by epoch-indexed share pricing, not by reducing the floor rate.
    pub fn accrued_floor_yield(
        &self,
        investor_id: &str,
        epochs_elapsed: u64,
        invested_units: u64,
    ) -> u64 {
        let floor_bps = self
            .shares
            .iter()
            .filter(|s| s.investor_id == investor_id)
            .map(|s| s.floor_apy_bps)
            .max()
            .unwrap_or(0);
        if floor_bps == 0 || epochs_elapsed == 0 {
            return 0;
        }
        (invested_units as f64 * floor_bps as f64 / 10_000.0
            * epochs_elapsed as f64
            / EPOCHS_PER_YEAR as f64)
            .floor() as u64
    }

    /// Redeem a share: returns `principal + accrued_floor_yield` if the pool allows.
    ///
    /// The pool must retain a solvency buffer = pool_balance × (1 − 1/reserve_ratio).
    /// If `reserve_available` is insufficient to cover yield, the shortfall accrues
    /// as `protocol_debt_units` and the caller receives principal + partial yield.
    pub fn redeem(
        &mut self,
        share_id: &str,
        pool_balance: u64,
        reserve_ratio: f64,
        epochs_elapsed: u64,
        reserve_available: u64,
    ) -> Result<u64, ShareError> {
        let pos = self
            .shares
            .iter()
            .position(|s| s.share_id == share_id)
            .ok_or(ShareError::ShareNotFound)?;
        let share = self.shares[pos].clone();
        let yield_units =
            self.accrued_floor_yield(&share.investor_id, epochs_elapsed, share.invested_units);

        // Solvency buffer: pool must keep pool_balance × (1 − 1/reserve_ratio).
        // This ensures the remaining pool can still cover outstanding UCR at the reserve ratio.
        let buffer = (pool_balance as f64 * (1.0 - 1.0 / reserve_ratio)).ceil() as u64;
        let redeemable_from_pool = pool_balance.saturating_sub(buffer);
        if share.invested_units > redeemable_from_pool {
            return Err(ShareError::InsufficientPoolForRedemption {
                requested: share.invested_units,
                available: redeemable_from_pool,
            });
        }

        // Cover yield from reserve; deficit accrues as protocol debt.
        let paid_yield = yield_units.min(reserve_available);
        let deficit = yield_units.saturating_sub(paid_yield);
        self.protocol_debt_units = self.protocol_debt_units.saturating_add(deficit);

        self.total_shares = self.total_shares.saturating_sub(share.shares);
        self.shares.remove(pos);
        Ok(share.invested_units.saturating_add(paid_yield))
    }

    pub fn share(&self, share_id: &str) -> Option<&PoolShare> {
        self.shares.iter().find(|s| s.share_id == share_id)
    }
}

#[derive(Debug, PartialEq)]
pub enum ShareError {
    ZeroPrincipal,
    PrincipalBelowSharePrice,
    ShareNotFound,
    InsufficientPoolForRedemption { requested: u64, available: u64 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genesis_share_issued_at_1_to_1_on_empty_pool() {
        let mut reg = PoolShareRegistry::new();
        let s = reg.issue_shares("inv-1", 1_000, true, 0, 0).unwrap();
        assert_eq!(s.floor_apy_bps, GENESIS_FLOOR_APY_BPS);
        assert_eq!(s.shares, 1_000);
        assert_eq!(reg.total_shares(), 1_000);
    }

    #[test]
    fn standard_share_priced_at_pool_value_per_share() {
        let mut reg = PoolShareRegistry::new();
        // Genesis: 1000 shares at price 1
        reg.issue_shares("gen", 1_000, true, 0, 0).unwrap();
        // Pool grew to 2000 (borrow fees doubled it) → price = 2000/1000 = 2
        let s = reg.issue_shares("inv-2", 1_000, false, 10, 2_000).unwrap();
        // 1000 principal / price 2 = 500 shares
        assert_eq!(s.shares, 500);
        assert_eq!(s.floor_apy_bps, STANDARD_FLOOR_APY_BPS);
    }

    #[test]
    fn ownership_bps_calculated_correctly() {
        let mut reg = PoolShareRegistry::new();
        // Both issue at price 1 (pool_value=0 → price=1)
        reg.issue_shares("a", 3_000, false, 0, 0).unwrap();
        reg.issue_shares("b", 7_000, false, 0, 0).unwrap();
        assert_eq!(reg.ownership_bps("a"), 3_000); // 30%
        assert_eq!(reg.ownership_bps("b"), 7_000); // 70%
    }

    #[test]
    fn floor_yield_scales_with_time_and_rate() {
        let mut reg = PoolShareRegistry::new();
        reg.issue_shares("inv", 10_000, true, 0, 0).unwrap();
        // 10% APY on 10_000 for one full year = 1_000
        let y = reg.accrued_floor_yield("inv", EPOCHS_PER_YEAR, 10_000);
        assert_eq!(y, 1_000);
    }

    #[test]
    fn floor_yield_applies_to_full_principal_regardless_of_ownership() {
        let mut reg = PoolShareRegistry::new();
        // Single investor owns 100% — floor applies to full principal, not prorated
        reg.issue_shares("inv", 10_000, true, 0, 0).unwrap();
        assert_eq!(reg.ownership_bps("inv"), 10_000); // 100%
        // Still gets full 10% APY on principal
        let y = reg.accrued_floor_yield("inv", EPOCHS_PER_YEAR, 10_000);
        assert_eq!(y, 1_000);
    }

    #[test]
    fn redeem_pays_principal_plus_yield_from_reserve() {
        let mut reg = PoolShareRegistry::new();
        let s = reg.issue_shares("inv", 10_000, false, 0, 0).unwrap();
        // half-year → 5% APY → yield = floor(10_000 × 0.05 × 0.5) = 250
        // pool=100_000, ratio=1.1 → buffer=ceil(100_000×0.0909)=9091, redeemable=90_909
        let payout = reg
            .redeem(&s.share_id, 100_000, 1.1, EPOCHS_PER_YEAR / 2, 1_000)
            .unwrap();
        assert_eq!(payout, 10_250);
        assert_eq!(reg.protocol_debt_units, 0);
    }

    #[test]
    fn redeem_deficit_accrues_as_protocol_debt() {
        let mut reg = PoolShareRegistry::new();
        let s = reg.issue_shares("inv", 10_000, false, 0, 0).unwrap();
        // yield = 250, reserve_available = 100 → deficit = 150
        let payout = reg
            .redeem(&s.share_id, 100_000, 1.1, EPOCHS_PER_YEAR / 2, 100)
            .unwrap();
        assert_eq!(payout, 10_100); // principal + 100 from reserve
        assert_eq!(reg.protocol_debt_units, 150);
    }

    #[test]
    fn redeem_blocked_when_pool_too_small() {
        let mut reg = PoolShareRegistry::new();
        let s = reg.issue_shares("inv", 10_000, false, 0, 0).unwrap();
        // pool=10_500, ratio=1.1 → buffer=ceil(10_500×0.0909)=955, redeemable=9_545 < 10_000
        let err = reg.redeem(&s.share_id, 10_500, 1.1, 0, 1_000).unwrap_err();
        assert!(matches!(err, ShareError::InsufficientPoolForRedemption { .. }));
    }

    #[test]
    fn zero_principal_rejected() {
        let mut reg = PoolShareRegistry::new();
        let err = reg.issue_shares("inv", 0, false, 0, 0).unwrap_err();
        assert_eq!(err, ShareError::ZeroPrincipal);
    }
}
