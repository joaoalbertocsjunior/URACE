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

use tracing;

/// Shared market-value redemption formula used by both `redeem_direct` and
/// the Contributor tranche in `RedemptionQueue`.
///
/// Returns `max(invested_units, floor(shares × current_share_price)) + paid_yield_units`.
pub(crate) fn redemption_payout(
    invested_units: u64,
    shares: u64,
    current_share_price: f64,
    paid_yield_units: u64,
) -> u64 {
    let market = (shares as f64 * current_share_price).floor() as u64;
    let principal_or_market = std::cmp::max(invested_units, market);
    principal_or_market.saturating_add(paid_yield_units)
}

/// Advisory threshold: 100 UCR. Crossing triggers a governance advisory (V4).
pub const PROTOCOL_DEBT_ADVISORY_UCR_UNITS: u64 = 100 * 100_000_000;

/// Genesis founding investor floor APY: 10%. Permanent.
pub const GENESIS_FLOOR_APY_BPS: u64 = 1_000;
/// Standard investor floor APY: 5%. Permanent.
pub const STANDARD_FLOOR_APY_BPS: u64 = 500;
/// Assumed epochs per year (1 epoch = 1 hour).
pub const EPOCHS_PER_YEAR: u64 = 8_760;

/// Constitutional-tier governance param wrapper — requires 66% quorum to change.
/// Mirrors `urace_governance::constitutional::ConstitutionalParam<T>`; kept local to
/// avoid a cross-crate dependency from urace-economics into urace-governance.
#[derive(Debug, Clone)]
pub struct ConstitutionalWrapper<T: Clone> {
    pub value: T,
    pub last_changed_epoch: u64,
}

impl<T: Clone> ConstitutionalWrapper<T> {
    pub fn new(value: T) -> Self {
        Self {
            value,
            last_changed_epoch: 0,
        }
    }
    pub fn get(&self) -> T {
        self.value.clone()
    }
}

/// Constitutional-tier wrapper for Floor APY — requires 66% quorum to change.
/// Callers that want governance-gated reads should use this instead of the const.
pub struct FloorApyParams {
    pub genesis_floor_apy_bps: ConstitutionalWrapper<u64>,
    pub standard_floor_apy_bps: ConstitutionalWrapper<u64>,
}

impl Default for FloorApyParams {
    fn default() -> Self {
        Self {
            genesis_floor_apy_bps: ConstitutionalWrapper::new(GENESIS_FLOOR_APY_BPS),
            standard_floor_apy_bps: ConstitutionalWrapper::new(STANDARD_FLOOR_APY_BPS),
        }
    }
}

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
        let floor_apy_bps = if is_genesis {
            GENESIS_FLOOR_APY_BPS
        } else {
            STANDARD_FLOOR_APY_BPS
        };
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
        (invested_units as f64 * floor_bps as f64 / 10_000.0 * epochs_elapsed as f64
            / EPOCHS_PER_YEAR as f64)
            .floor() as u64
    }

    /// Redeem a share: returns `market_value + accrued_floor_yield` if the pool allows.
    ///
    /// `market_value = max(invested_units, shares × current_share_price)` — the investor
    /// captures upside when the pool has grown, and the floor guarantee ensures they never
    /// receive less than their original principal.
    ///
    /// The pool must retain a solvency buffer = pool_balance × (1 − 1/reserve_ratio).
    /// If `reserve_available` is insufficient to cover yield, the shortfall accrues
    /// as `protocol_debt_units` and the caller receives market_value + partial yield.
    ///
    /// Raw settlement path — call only after redemption queue gates have passed.
    pub(crate) fn redeem_direct(
        &mut self,
        share_id: &str,
        pool_balance: u64,
        reserve_ratio: f64,
        epochs_elapsed: u64,
        sub_pools: &mut crate::sub_pools::SubPoolRegistry,
    ) -> Result<u64, ShareError> {
        let pos = self
            .shares
            .iter()
            .position(|s| s.share_id == share_id)
            .ok_or(ShareError::ShareNotFound)?;
        let share = self.shares[pos].clone();

        // Market value: shares × current price, floored at original principal.
        let current_price = self.share_price(pool_balance);
        // Use the shared formula so redeem_direct and RedemptionQueue::Contributor agree.
        let market_value =
            redemption_payout(share.invested_units, share.shares, current_price as f64, 0);

        let yield_units =
            self.accrued_floor_yield(&share.investor_id, epochs_elapsed, share.invested_units);

        // Solvency buffer: pool must keep pool_balance × (1 − 1/reserve_ratio).
        let buffer = (pool_balance as f64 * (1.0 - 1.0 / reserve_ratio)).ceil() as u64;
        let redeemable_from_pool = pool_balance.saturating_sub(buffer);
        if market_value > redeemable_from_pool {
            return Err(ShareError::InsufficientPoolForRedemption {
                requested: market_value,
                available: redeemable_from_pool,
            });
        }

        // Cover yield from sub-pools (yield → insurance → deficit).
        let payout = sub_pools.pay_yield(yield_units);
        let paid_yield = payout
            .paid_from_yield
            .saturating_add(payout.paid_from_insurance);
        if payout.deficit_units > 0 {
            let new_total = self
                .protocol_debt_units
                .saturating_add(payout.deficit_units);
            tracing::warn!(
                delta = payout.deficit_units,
                cumulative = new_total,
                "ProtocolDebtIncreased"
            );
            if new_total >= PROTOCOL_DEBT_ADVISORY_UCR_UNITS {
                tracing::warn!(
                    cumulative = new_total,
                    threshold = PROTOCOL_DEBT_ADVISORY_UCR_UNITS,
                    "ProtocolDebtAdvisoryThresholdCrossed"
                );
            }
            self.protocol_debt_units = new_total;
        }

        self.total_shares = self.total_shares.saturating_sub(share.shares);
        self.shares.remove(pos);
        Ok(redemption_payout(
            share.invested_units,
            share.shares,
            current_price as f64,
            paid_yield,
        ))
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
    fn redeem_at_par_pays_principal_plus_yield() {
        // Two investors each put in 5_000 at pool_value=0 → 5_000 shares each at price 1.
        // Pool stays at 10_000 (at par). price=1, market_value=5_000.
        // buffer=ceil(10_000×0.0909)=910, redeemable=9_090 >= 5_000 ✓
        // half-year 5% APY on 5_000 → yield=floor(5_000×0.05×0.5)=125
        let mut reg = PoolShareRegistry::new();
        reg.issue_shares("inv-a", 5_000, false, 0, 0).unwrap();
        let sb = reg.issue_shares("inv-b", 5_000, false, 0, 0).unwrap();
        let mut sub_pools =
            crate::sub_pools::SubPoolRegistry::new(urace_config::SubPoolConfig::default());
        sub_pools.deposit(2_000); // yield=1800 ≥ 125 needed
        let payout = reg
            .redeem_direct(
                &sb.share_id,
                10_000,
                1.1,
                EPOCHS_PER_YEAR / 2,
                &mut sub_pools,
            )
            .unwrap();
        assert_eq!(payout, 5_125); // 5_000 principal + 125 yield
        assert_eq!(reg.protocol_debt_units, 0);
    }

    #[test]
    fn redeem_market_value_captures_pool_growth() {
        let mut reg = PoolShareRegistry::new();
        // Issue 1_000 shares at price 1 (pool=0).
        let s = reg.issue_shares("inv", 1_000, false, 0, 0).unwrap();
        assert_eq!(s.shares, 1_000);
        // Pool grew to 5_000 → price = 5_000/1_000 = 5 → market_value = 5_000
        // buffer = ceil(5_000 × (1-1/1.1)) = ceil(5_000 × 0.0909) = 455
        // redeemable = 5_000 - 455 = 4_545 >= 5_000? No — 4_545 < 5_000.
        // Use larger pool: pool=50_000, 1_000 shares → price=50, market=50_000
        // buffer=ceil(50_000×0.0909)=4_546, redeemable=45_454 < 50_000 still blocked.
        // Keep it simple: pool=10_000 total, single investor owns all 1_000 shares.
        // price=10_000/1_000=10, market=10_000, buffer=ceil(10_000×0.0909)=910, redeemable=9_090
        // 10_000 > 9_090 → blocked. Need pool big enough relative to investment.
        //
        // The correct test: pool=100_000, only 1_000 shares outstanding.
        // price=100, market=100_000. buffer=9_091, redeemable=90_909 < 100_000 → blocked.
        //
        // The solvency buffer design means you can never redeem 100% of pool.
        // Test market_value > invested_units when pool has grown AND is large enough:
        // Issue 100 shares, pool grows to 100_000 (100_000/100=1000 per share).
        let mut reg2 = PoolShareRegistry::new();
        let s2 = reg2.issue_shares("inv", 100, false, 0, 0).unwrap(); // 100 shares at price 1
                                                                      // Pool grew 1000x to 100_000. price=1000, market_value=100_000.
                                                                      // buffer=ceil(100_000×0.0909)=9091, redeemable=90_909 >= 100_000? No, 90_909 < 100_000.
                                                                      //
                                                                      // Market value correctly exceeds principal. The solvency gate may block full redemption
                                                                      // when the investor owns a large fraction of the pool — that is correct behavior.
                                                                      // Test that market_value IS computed (not just principal) by checking InsufficientPool
                                                                      // is triggered with requested=100_000 not requested=100.
        let mut sub_pools =
            crate::sub_pools::SubPoolRegistry::new(urace_config::SubPoolConfig::default());
        let err = reg2
            .redeem_direct(&s2.share_id, 100_000, 1.1, 0, &mut sub_pools)
            .unwrap_err();
        assert!(matches!(
            err,
            ShareError::InsufficientPoolForRedemption {
                requested: 100_000,
                ..
            }
        ));
    }

    #[test]
    fn redeem_deficit_accrues_as_protocol_debt() {
        let _reg = PoolShareRegistry::new();
        // 10 shares issued, pool stays at 1_000 → price=100, market=1_000.
        // buffer=ceil(1_000×0.0909)=91, redeemable=909 < 1_000 → blocked.
        // Use ratio=1.01 (tiny buffer): buffer=ceil(1_000×0.0099)=10, redeemable=990.
        // market_value = 10 shares × price(1_000/10=100) = 1_000 > 990 → still blocked.
        // Use pool much larger than investment: 10 shares, pool=1_000_000.
        // price=100_000, market=1_000_000. Too large.
        // Correct approach: issue shares when pool is large so each share is cheap.
        // 10_000 shares issued at pool=0 (price=1), pool stays at 10_000 → price=1, market=10_000.
        // buffer=ceil(10_000×0.0909)=910, redeemable=9_090 < 10_000 → still blocked.
        // Use ratio=1.001: buffer=ceil(10_000×0.001)=10, redeemable=9_990 < 10_000 → blocked.
        // The solvency buffer always blocks redemption of 100% of pool for sole investor.
        // Test deficit with partial ownership: two investors, one redeems.
        let mut reg2 = PoolShareRegistry::new();
        reg2.issue_shares("inv-a", 5_000, false, 0, 0).unwrap();
        let sb = reg2.issue_shares("inv-b", 5_000, false, 0, 0).unwrap();
        // total shares=10_000, pool=20_000, price=2, market_b=5_000×2=10_000.
        // buffer=ceil(20_000×0.0909)=1819, redeemable=18_181 >= 10_000 ✓
        // half-year 5% APY on 5_000 → yield=125. sub_pools yield=50, ins=0 → deficit=75.
        let mut sub_pools = crate::sub_pools::SubPoolRegistry::new(urace_config::SubPoolConfig {
            yield_fraction: 1.0,
            insurance_fraction: 0.0,
            operations_fraction: 0.0,
        });
        sub_pools.deposit(50); // yield=50, ins=0, ops=0
        let payout = reg2
            .redeem_direct(
                &sb.share_id,
                20_000,
                1.1,
                EPOCHS_PER_YEAR / 2,
                &mut sub_pools,
            )
            .unwrap();
        assert_eq!(payout, 10_050); // market_value=10_000 + 50 from reserve
        assert_eq!(reg2.protocol_debt_units, 75);
    }

    #[test]
    fn redeem_blocked_when_pool_too_small() {
        let mut reg = PoolShareRegistry::new();
        // 10_000 shares, pool=10_500, price=1, market=10_000.
        // buffer=ceil(10_500×0.0909)=955, redeemable=9_545 < 10_000 → blocked.
        let s = reg.issue_shares("inv", 10_000, false, 0, 0).unwrap();
        let mut sub_pools =
            crate::sub_pools::SubPoolRegistry::new(urace_config::SubPoolConfig::default());
        sub_pools.deposit(1_000);
        let err = reg
            .redeem_direct(&s.share_id, 10_500, 1.1, 0, &mut sub_pools)
            .unwrap_err();
        assert!(matches!(
            err,
            ShareError::InsufficientPoolForRedemption { .. }
        ));
    }

    #[test]
    fn zero_principal_rejected() {
        let mut reg = PoolShareRegistry::new();
        let err = reg.issue_shares("inv", 0, false, 0, 0).unwrap_err();
        assert_eq!(err, ShareError::ZeroPrincipal);
    }

    #[test]
    fn redemption_payout_floor_is_invested_units() {
        use crate::pool_shares::redemption_payout;
        assert_eq!(redemption_payout(100, 10, 5.0, 0), 100); // 10*5=50 < 100 → floor=100
        assert_eq!(redemption_payout(100, 10, 15.0, 0), 150); // 10*15=150 > 100 → 150
        assert_eq!(redemption_payout(100, 0, 10.0, 7), 107); // 0 shares + 7 yield
    }

    #[test]
    fn floor_apy_params_defaults_match_constants() {
        let p = FloorApyParams::default();
        assert_eq!(p.genesis_floor_apy_bps.get(), GENESIS_FLOOR_APY_BPS);
        assert_eq!(p.standard_floor_apy_bps.get(), STANDARD_FLOOR_APY_BPS);
    }
}
