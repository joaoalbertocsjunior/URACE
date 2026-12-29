//! End-to-end economic scenario harness.
//!
//! Exercises: genesis deposit → minting → subsidy claims → treasury breaker
//! trip → redemptions across tranches → supply invariant assertions.

use urace_config::{
    MintVestingConfig, RedemptionQueueConfig, SubPoolConfig, TreasuryBreakerConfig,
};
use urace_economics::{
    BackingContext, BackingInvariantCheck, BootstrapSubsidyLedger, EpochFlowSample,
    MintVestingLedger, PoolShareRegistry, RedemptionQueue, RedemptionRequest, RedemptionTranche,
    SubPoolRegistry, TreasuryBreaker, TreasuryBreakerState, GENESIS_FLOOR_APY_BPS,
};

// ── Mock backing invariant ────────────────────────────────────────────────────

struct AlwaysBacked;
impl BackingInvariantCheck for AlwaysBacked {
    fn is_backed(&self, _peg_rate: u64, _reserve_ratio: f64) -> bool {
        true
    }
}
fn ok_ctx(b: &AlwaysBacked) -> BackingContext<'_, AlwaysBacked> {
    BackingContext {
        registry: b,
        peg_rate: 1,
        reserve_ratio: 1.0,
    }
}

// ── Scenario 1: genesis deposit → shares issued ───────────────────────────────

#[test]
fn s01_genesis_deposit_issues_shares() {
    let mut registry = PoolShareRegistry::new();
    let share = registry
        .issue_shares("gen-1", 10_000_000_000_000, true, 0, 0)
        .unwrap();
    assert_eq!(share.floor_apy_bps, GENESIS_FLOOR_APY_BPS);
    assert!(registry.total_shares() > 0);
}

// ── Scenario 2: 10 epochs of minting + subsidy claims ────────────────────────

#[test]
fn s02_mint_vesting_and_subsidy_claims() {
    let vest_config = MintVestingConfig {
        vest_epochs: 10,
        cliff_only: false,
        enabled: true,
    };
    let mut vesting = MintVestingLedger::new(vest_config);
    let backing = AlwaysBacked;

    // Large genesis pool so subsidy doesn't exhaust
    let mut subsidy = BootstrapSubsidyLedger::new(1_000_000_000_000_000);

    for epoch in 0..10u64 {
        // Record a vesting position: 50_000_000 units minted at this epoch
        let minted = 50_000_000u64;
        vesting.record_mint("c-1", minted, epoch);

        // Claim subsidy
        let ctx = ok_ctx(&backing);
        let _subsidy_amount = subsidy
            .claim_contributor_subsidy("c-1", 0.5, epoch, 0, &ctx)
            .unwrap();
    }

    // After 10 epochs, all positions should be fully vested (vest_epochs=10)
    let total_vested = vesting.vested_units("c-1", 10);
    assert!(total_vested > 0, "expected vested units after 10 epochs");
}

// ── Scenario 3: treasury breaker trip ────────────────────────────────────────

#[test]
fn s03_treasury_breaker_trips_on_consecutive_negative_flow() {
    let config = TreasuryBreakerConfig {
        consecutive_negative_epochs_to_trip: 3,
        trip_reserve_ratio_floor: 1.02,
        recovery_positive_epochs: 7,
        enabled: true,
    };
    let mut breaker = TreasuryBreaker::new(config);

    // 3 consecutive negative-flow epochs → trip
    for epoch in 0..3u64 {
        let sample = EpochFlowSample {
            epoch,
            deposits_units: 0,
            borrow_fees_units: 0,
            settlement_fees_units: 0,
            redemptions_units: 100,
            subsidies_units: 50,
            payouts_units: 50,
        };
        let tripped = breaker.record_epoch(sample, 1.1);
        if epoch == 2 {
            assert!(tripped, "should trip on 3rd consecutive negative epoch");
        }
    }
    assert!(matches!(breaker.state(), TreasuryBreakerState::Open));
}

// ── Scenario 4: redemptions across tranches ──────────────────────────────────

#[test]
fn s04_redemption_queue_tranching() {
    let queue_config = RedemptionQueueConfig {
        max_units_per_epoch: 5_000_000_000,
        overflow_policy: urace_config::QueueOverflowPolicy::RejectExcess,
        max_queue_depth: 1_000,
    };
    let mut queue = RedemptionQueue::new(queue_config);

    // Genesis investor redeems 2 UCR
    queue
        .submit(RedemptionRequest {
            request_id: "req-gen-1".to_owned(),
            holder_id: "gen-1".to_owned(),
            share_id: Some("share-1".to_owned()),
            amount_units: 200_000_000,
            tranche: RedemptionTranche::GenesisFloor,
            submitted_at_epoch: 0,
            skip_count: 0,
        })
        .unwrap();

    // Contributor redeems 1 UCR
    queue
        .submit(RedemptionRequest {
            request_id: "req-c-1".to_owned(),
            holder_id: "c-1".to_owned(),
            share_id: None,
            amount_units: 100_000_000,
            tranche: RedemptionTranche::Contributor,
            submitted_at_epoch: 0,
            skip_count: 0,
        })
        .unwrap();

    assert_eq!(queue.pending_count(), 2);

    // Advance epoch with enough pool balance
    let serviced = queue.advance_epoch(1, 10_000_000_000, 1.1, None);
    // GenesisFloor should be serviced first, then Contributor
    assert!(!serviced.is_empty(), "expected serviced requests");

    let genesis_serviced = serviced
        .iter()
        .any(|r| r.tranche == RedemptionTranche::GenesisFloor);
    assert!(genesis_serviced, "genesis tranche should be serviced");
}

// ── Scenario 5: sub-pool accounting ──────────────────────────────────────────

#[test]
fn s05_sub_pool_deposit_and_yield_payout() {
    let mut sub_pools = SubPoolRegistry::new(SubPoolConfig::default());

    // Deposit 1000 UCR worth → splits 90/5/5
    sub_pools.deposit(1_000_000_000_000);
    let yield_expected = 900_000_000_000u64;
    let ins_expected = 50_000_000_000u64;
    let ops_expected = 50_000_000_000u64;

    assert_eq!(sub_pools.yield_units, yield_expected);
    assert_eq!(sub_pools.insurance_units, ins_expected);
    assert_eq!(sub_pools.operations_units, ops_expected);

    // Pay yield of 500 UCR → drawn from yield only
    let result = sub_pools.pay_yield(500_000_000_000);
    assert_eq!(result.paid_from_yield, 500_000_000_000);
    assert_eq!(result.paid_from_insurance, 0);
    assert_eq!(result.deficit_units, 0);
}

// ── Scenario 6: end-state supply invariant ───────────────────────────────────

#[test]
fn s06_mint_and_burn_supply_invariant() {
    use urace_ledger::BurnOnRedemptionLedger;

    let mut burn_ledger = BurnOnRedemptionLedger::new();

    // Simulate: 100 UCR minted, 60 UCR redeemed → 40 UCR outstanding
    let minted_units: u64 = 10_000_000_000; // 100 UCR
    let redeemed_units: u64 = 6_000_000_000; // 60 UCR

    burn_ledger.burn("c-1", redeemed_units, 5, "req-1").unwrap();
    let burned = burn_ledger.cumulative_burned();
    let outstanding = minted_units - burned;

    assert_eq!(burned, redeemed_units);
    assert_eq!(outstanding, 4_000_000_000); // 40 UCR remains

    // Invariant: burn entries are append-only, never deleted
    assert_eq!(burn_ledger.entries().len(), 1);
}
