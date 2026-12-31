use parking_lot::Mutex;
use std::sync::Arc;

use crate::credit_ledger::CreditLedger;
use crate::tokenomics::{within_epoch_supply_cap, within_pool_backing};
#[allow(deprecated)]
use urace_economics::BASE_REWARD_PER_SCORE_DELTA;
use urace_economics::multi_party_payout::{
    settle as settle_multi_party, PayoutError, PayoutIdempotencyLedger, Weight,
};
use urace_economics::{
    log_emission_amount, volume_scaled_supply_cap, EconomicEntitlement, EntitlementReason,
    MINT_MIN_SCORE_DELTA,
};

#[derive(Debug, thiserror::Error)]
pub enum RewardError {
    #[error("ledger error: {0}")]
    Ledger(String),
    #[error("peer cap exceeded for peer '{0}'")]
    PeerCapExceeded(String),
    /// Minting refused because the settlement rail peg rate is zero.
    ///
    /// A zero peg rate means no rail is configured for the preferred settlement rail;
    /// minting without a redeemable peg violates the UCR economic invariant.
    #[error("peg rate is zero for rail — configure PegConfig before minting")]
    ZeroPegRate,
    #[error("multi-party payout rejected: {0}")]
    MultiPartyPayout(String),
}

impl From<PayoutError> for RewardError {
    fn from(e: PayoutError) -> Self {
        RewardError::MultiPartyPayout(e.to_string())
    }
}

pub struct AcceptanceRewardEngine {
    credit_ledger: Arc<CreditLedger>,
    total_issued_ucr: Arc<Mutex<u128>>,
    max_supply_ucr: u128,
    epoch_target_ucr: u128,
    /// Hard cap on total UCR issued in the current epoch (base units). `0` = uncapped.
    epoch_supply_cap: u128,
    /// Satoshis per UCR base unit from the active peg config. `0` = no Lightning rail configured.
    peg_rate_sat_per_ucr: u64,
    /// Stablecoin units per UCR base unit from the active peg config. `0` = no EVM rail configured.
    peg_rate_stablecoin_per_ucr: u64,
    /// Genesis pool seeding: credit this many base units to the genesis account on first mint.
    genesis_pool_units: u64,
    genesis_pool_seeded: Arc<Mutex<bool>>,
    /// Real-money pool balance in UCR base units available to back new issuance. `0` = unchecked.
    pool_balance_units: u64,
    /// Cumulative proof-backed borrow volume in the current epoch window (UCR base units).
    /// When > 0, `compute_entitlement` uses `volume_scaled_supply_cap` instead of `max_supply_ucr`.
    volume_borrow_total: u64,
}

impl AcceptanceRewardEngine {
    pub fn new(
        credit_ledger: Arc<CreditLedger>,
        max_supply_ucr: u128,
        epoch_target_ucr: u128,
    ) -> Self {
        Self {
            credit_ledger,
            total_issued_ucr: Arc::new(Mutex::new(0)),
            max_supply_ucr,
            epoch_target_ucr,
            epoch_supply_cap: 0,
            peg_rate_sat_per_ucr: 1,
            peg_rate_stablecoin_per_ucr: 1,
            genesis_pool_units: 0,
            genesis_pool_seeded: Arc::new(Mutex::new(false)),
            pool_balance_units: 0,
            volume_borrow_total: 0,
        }
    }

    /// Set the epoch supply cap (base units). `0` leaves the engine uncapped.
    pub fn with_epoch_supply_cap(mut self, cap: u128) -> Self {
        self.epoch_supply_cap = cap;
        self
    }

    /// Configure peg rates from the active `PegConfig`.
    ///
    /// Both rates must be > 0 for the preferred rail before `reward_acceptance` will
    /// issue credits. A zero rate causes `reward_acceptance` to return `Err(ZeroPegRate)`.
    pub fn with_peg_rates(mut self, sat_per_ucr: u64, stablecoin_per_ucr: u64) -> Self {
        self.peg_rate_sat_per_ucr = sat_per_ucr;
        self.peg_rate_stablecoin_per_ucr = stablecoin_per_ucr;
        self
    }

    /// Configure genesis pool seeding — credits `genesis_pool_units` to `"genesis"` on the
    /// first successful mint. Idempotent after first call.
    pub fn with_genesis_pool(mut self, genesis_pool_units: u64) -> Self {
        self.genesis_pool_units = genesis_pool_units;
        self
    }

    /// Set the real-money pool balance (UCR base units) used for the backing invariant.
    /// `0` disables the pool backing check (default — engine is unconstrained by pool).
    pub fn with_pool_balance(mut self, pool_balance_units: u64) -> Self {
        self.pool_balance_units = pool_balance_units;
        self
    }

    /// Set the cumulative proof-backed borrow volume for the current epoch window.
    /// When > 0, `compute_entitlement` uses `volume_scaled_supply_cap` for the effective cap.
    /// `0` falls back to `max_supply_ucr` (backward compatible).
    pub fn with_volume(mut self, volume: u64) -> Self {
        self.volume_borrow_total = volume;
        self
    }

    /// Wave 9 (ECO-SPEC-1): compute an economic entitlement without issuing any
    /// native token. Returns `None` if `score_delta <= MINT_MIN_SCORE_DELTA` OR if
    /// the epoch supply cap has been reached. Otherwise returns `Some` scaled by the
    /// current logarithmic emission rate.
    ///
    /// No side effects — the caller decides whether to settle via an external
    /// `SettlementAdapter` or hand the entitlement to an auditor. The internal
    /// `total_issued_ucr` counter is NOT bumped by this method.
    pub fn compute_entitlement(
        &self,
        peer_id: &str,
        score_delta: i64,
        work_ref: &str,
        epoch: u64,
        authority_ref: &str,
    ) -> Option<EconomicEntitlement> {
        if (score_delta as f64) <= MINT_MIN_SCORE_DELTA {
            return None;
        }
        let total_issued = *self.total_issued_ucr.lock();
        #[allow(deprecated)]
        let scaled_delta =
            (score_delta.unsigned_abs() as u64).saturating_mul(BASE_REWARD_PER_SCORE_DELTA) as i64;
        let effective_max = if self.volume_borrow_total > 0 {
            volume_scaled_supply_cap(self.volume_borrow_total, 10.0, self.max_supply_ucr)
        } else {
            self.max_supply_ucr
        };
        let amount = log_emission_amount(scaled_delta, total_issued, effective_max);
        if amount <= 0 {
            return None;
        }
        let epoch_cap = self.epoch_supply_cap as i64;
        if epoch_cap > 0 && !within_epoch_supply_cap(total_issued as i64, amount, epoch_cap) {
            tracing::warn!(
                total_issued,
                epoch_cap,
                "epoch supply cap reached — entitlement suppressed"
            );
            return None;
        }
        Some(EconomicEntitlement::new(
            peer_id,
            amount as u64,
            EntitlementReason::ContributionReward { score_delta },
            epoch,
            format!("{authority_ref}:{work_ref}"),
        ))
    }

    pub fn reward_acceptance(
        &self,
        peer_id: &str,
        quality_score: f64,
        baseline_score: f64,
        work_id: &str,
    ) -> Result<u128, RewardError> {
        let score_delta = quality_score - baseline_score;

        if score_delta <= MINT_MIN_SCORE_DELTA {
            return Ok(0);
        }

        // Both peg rates must be non-zero to ensure UCR is redeemable on at least one rail.
        if self.peg_rate_sat_per_ucr == 0 && self.peg_rate_stablecoin_per_ucr == 0 {
            return Err(RewardError::ZeroPegRate);
        }

        let total_issued = *self.total_issued_ucr.lock();

        // scale score_delta to base units for emission calculation
        let delta_base = (score_delta * self.epoch_target_ucr as f64) as i64;
        let mint_amount =
            log_emission_amount(delta_base, total_issued, self.max_supply_ucr) as u128;

        if mint_amount == 0 {
            return Ok(0);
        }

        let epoch_cap = self.epoch_supply_cap as i64;
        if epoch_cap > 0
            && !within_epoch_supply_cap(total_issued as i64, mint_amount as i64, epoch_cap)
        {
            tracing::warn!(
                total_issued,
                epoch_cap,
                "epoch supply cap reached — reward suppressed"
            );
            return Ok(0);
        }

        // Backing invariant: pool must be able to cover total_issued + mint_amount.
        if self.pool_balance_units > 0 {
            let peg_rate = if self.peg_rate_sat_per_ucr > 0 {
                self.peg_rate_sat_per_ucr
            } else {
                self.peg_rate_stablecoin_per_ucr
            };
            if !within_pool_backing(
                total_issued as u64,
                mint_amount as u64,
                self.pool_balance_units,
                peg_rate,
            ) {
                tracing::warn!(
                    total_issued,
                    mint_amount,
                    pool_balance = self.pool_balance_units,
                    peg_rate,
                    "pool backing invariant violated — reward suppressed"
                );
                return Ok(0);
            }
        }

        self.credit_ledger
            .credit(
                peer_id,
                mint_amount as i64,
                "acceptance_reward",
                Some(work_id),
            )
            .map_err(|e| {
                if e.to_string().contains("peer cap") {
                    RewardError::PeerCapExceeded(peer_id.to_owned())
                } else {
                    RewardError::Ledger(e.to_string())
                }
            })?;

        *self.total_issued_ucr.lock() += mint_amount;

        // Seed the genesis pool on the first mint if configured.
        if self.genesis_pool_units > 0 {
            let mut seeded = self.genesis_pool_seeded.lock();
            if !*seeded {
                let _ = self.credit_ledger.credit(
                    "genesis",
                    self.genesis_pool_units as i64,
                    "genesis_pool_seed",
                    Some("genesis"),
                );
                *seeded = true;
            }
        }

        Ok(mint_amount)
    }

    /// Distribute acceptance rewards proportionally across `publisher_weights`.
    ///
    /// `publisher_weights` is a slice of (publisher_id, weight_bps) where bps
    /// sum to 10_000. Total mint is computed once then split proportionally.
    /// Returns the total amount minted (sum across all publishers).
    pub fn reward_acceptance_weighted(
        &self,
        publisher_weights: &[(String, u64)],
        quality_score: f64,
        baseline_score: f64,
        work_id: &str,
    ) -> Result<u128, RewardError> {
        if publisher_weights.is_empty() {
            return Ok(0);
        }
        let score_delta = quality_score - baseline_score;
        if score_delta <= MINT_MIN_SCORE_DELTA {
            return Ok(0);
        }
        let total_issued = *self.total_issued_ucr.lock();
        let delta_base = (score_delta * self.epoch_target_ucr as f64) as i64;
        let total_mint =
            urace_economics::log_emission_amount(delta_base, total_issued, self.max_supply_ucr)
                as u128;
        if total_mint == 0 {
            return Ok(0);
        }

        let total_weight: u64 = publisher_weights.iter().map(|(_, w)| w).sum();
        if total_weight == 0 {
            return Ok(0);
        }

        // Backing invariant check before distributing any share.
        if self.pool_balance_units > 0 {
            let peg_rate = if self.peg_rate_sat_per_ucr > 0 {
                self.peg_rate_sat_per_ucr
            } else {
                self.peg_rate_stablecoin_per_ucr
            };
            if !within_pool_backing(
                total_issued as u64,
                total_mint as u64,
                self.pool_balance_units,
                peg_rate,
            ) {
                tracing::warn!(
                    total_issued,
                    total_mint,
                    pool_balance = self.pool_balance_units,
                    peg_rate,
                    "pool backing invariant violated — weighted reward suppressed"
                );
                return Ok(0);
            }
        }

        // Compute floored per-publisher shares.
        let mut payouts: Vec<u128> = publisher_weights
            .iter()
            .map(|(_, weight)| (total_mint * (*weight as u128)) / (total_weight as u128))
            .collect();

        // Redistribute dust (total_mint - sum(payouts)) one unit at a time in deterministic
        // (lexicographic publisher_id) order so sum(payouts) == total_mint always.
        let total_paid: u128 = payouts.iter().sum();
        let mut dust = total_mint.saturating_sub(total_paid);
        if dust > 0 {
            let mut sorted_indices: Vec<usize> = (0..payouts.len()).collect();
            sorted_indices.sort_by_key(|&i| &publisher_weights[i].0);
            for &idx in sorted_indices.iter() {
                if dust == 0 {
                    break;
                }
                payouts[idx] = payouts[idx].saturating_add(1);
                dust -= 1;
            }
        }

        // Credit each publisher and accumulate total.
        let mut total_credited: u128 = 0;
        for (idx, (peer_id, _weight)) in publisher_weights.iter().enumerate() {
            let share = payouts[idx];
            if share == 0 {
                continue;
            }
            self.credit_ledger
                .credit(
                    peer_id,
                    share as i64,
                    "acceptance_reward_weighted",
                    Some(work_id),
                )
                .map_err(|e| {
                    if e.to_string().contains("peer cap") {
                        RewardError::PeerCapExceeded(peer_id.clone())
                    } else {
                        RewardError::Ledger(e.to_string())
                    }
                })?;
            total_credited += share;
        }
        *self.total_issued_ucr.lock() += total_credited;
        Ok(total_credited)
    }

    /// Multi-party acceptance reward (Phase 7d).
    ///
    /// Delegates validation, dust, and idempotency to
    /// `urace_economics::multi_party_payout::settle` — the canonical engine.
    /// Weights must sum to `BPS_FULL = 10_000`; `verifier_id` must not appear
    /// in `contributors`; `(work_id, epoch)` must not have been settled.
    ///
    /// Each credit row is tagged `acceptance_reward_multiparty` so downstream
    /// audit can distinguish it from the legacy weighted path.
    pub fn reward_acceptance_multiparty(
        &self,
        payout_ledger: &mut PayoutIdempotencyLedger,
        contributors: &[Weight],
        verifier_id: &str,
        quality_score: f64,
        baseline_score: f64,
        work_id: &str,
        epoch: u64,
    ) -> Result<u128, RewardError> {
        let score_delta = quality_score - baseline_score;
        if score_delta <= MINT_MIN_SCORE_DELTA {
            return Ok(0);
        }
        let total_issued = *self.total_issued_ucr.lock();
        let delta_base = (score_delta * self.epoch_target_ucr as f64) as i64;
        let total_mint = urace_economics::log_emission_amount(
            delta_base,
            total_issued,
            self.max_supply_ucr,
        ) as u128;
        if total_mint == 0 {
            return Ok(0);
        }

        if self.pool_balance_units > 0 {
            let peg_rate = if self.peg_rate_sat_per_ucr > 0 {
                self.peg_rate_sat_per_ucr
            } else {
                self.peg_rate_stablecoin_per_ucr
            };
            if !within_pool_backing(
                total_issued as u64,
                total_mint as u64,
                self.pool_balance_units,
                peg_rate,
            ) {
                tracing::warn!(
                    total_issued,
                    total_mint,
                    pool_balance = self.pool_balance_units,
                    peg_rate,
                    "pool backing invariant violated — multi-party reward suppressed"
                );
                return Ok(0);
            }
        }

        let splits = settle_multi_party(
            payout_ledger,
            work_id.to_string(),
            epoch,
            verifier_id,
            total_mint,
            contributors,
        )?;

        let mut total_credited: u128 = 0;
        for split in splits {
            if split.units == 0 {
                continue;
            }
            self.credit_ledger
                .credit(
                    &split.contributor_id,
                    split.units as i64,
                    "acceptance_reward_multiparty",
                    Some(work_id),
                )
                .map_err(|e| {
                    if e.to_string().contains("peer cap") {
                        RewardError::PeerCapExceeded(split.contributor_id.clone())
                    } else {
                        RewardError::Ledger(e.to_string())
                    }
                })?;
            total_credited += split.units;
        }
        *self.total_issued_ucr.lock() += total_credited;
        Ok(total_credited)
    }
}

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;
    use crate::credit_ledger::CreditLedger;
    use tempfile::tempdir;
    use urace_economics::DEFAULT_MAX_SUPPLY_UCR;

    const KEY: [u8; 32] = *b"acceptance-reward-test-key------";

    fn make_engine(tmp_path: &std::path::Path) -> (Arc<CreditLedger>, AcceptanceRewardEngine) {
        let ledger = Arc::new(CreditLedger::open(tmp_path.join("credit.jsonl"), KEY).unwrap());
        let engine =
            AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000);
        (ledger, engine)
    }

    #[test]
    fn positive_delta_mints_ucr() {
        let dir = tempdir().unwrap();
        let (ledger, engine) = make_engine(dir.path());

        let mint = engine
            .reward_acceptance("peer-1", 0.9, 0.5, "work-1")
            .unwrap();

        assert!(mint > 0, "positive score delta must mint tokens");
        let balance = ledger.balance("peer-1").unwrap();
        assert_eq!(balance, mint as i64, "balance must equal minted amount");
    }

    #[test]
    fn zero_delta_no_mint() {
        let dir = tempdir().unwrap();
        let (ledger, engine) = make_engine(dir.path());

        let mint = engine
            .reward_acceptance("peer-1", 0.7, 0.7, "work-1")
            .unwrap();

        assert_eq!(mint, 0, "zero score delta must not mint");
        assert_eq!(
            ledger.balance("peer-1").unwrap(),
            0,
            "balance must remain zero"
        );
    }

    #[test]
    fn negative_delta_no_mint() {
        let dir = tempdir().unwrap();
        let (ledger, engine) = make_engine(dir.path());

        let mint = engine
            .reward_acceptance("peer-1", 0.4, 0.8, "work-1")
            .unwrap();

        assert_eq!(mint, 0, "negative score delta must not mint");
        assert_eq!(ledger.balance("peer-1").unwrap(), 0);
    }

    #[test]
    fn mint_below_score_delta_threshold() {
        let dir = tempdir().unwrap();
        let (ledger, engine) = make_engine(dir.path());

        // score_delta = MINT_MIN_SCORE_DELTA (0.0) is exactly at threshold — no mint.
        let delta_at_threshold = MINT_MIN_SCORE_DELTA;
        let mint = engine
            .reward_acceptance("peer-1", 0.5 + delta_at_threshold, 0.5, "work-1")
            .unwrap();

        assert_eq!(
            mint, 0,
            "score_delta at exactly MINT_MIN_SCORE_DELTA must not mint"
        );
        assert_eq!(ledger.balance("peer-1").unwrap(), 0);
    }

    #[test]
    fn total_issued_tracks_across_calls() {
        let dir = tempdir().unwrap();
        let (ledger, engine) = make_engine(dir.path());

        let mint1 = engine
            .reward_acceptance("peer-1", 0.9, 0.5, "work-1")
            .unwrap();
        assert!(mint1 > 0);

        let mint2 = engine
            .reward_acceptance("peer-2", 0.9, 0.5, "work-2")
            .unwrap();

        // total_issued grows; logarithmic curve means mint2 <= mint1
        let total = *engine.total_issued_ucr.lock();
        assert_eq!(total, mint1 + mint2, "total_issued must accumulate");
        assert!(
            mint2 <= mint1,
            "second mint must be <= first due to logarithmic decay"
        );
        let _ = ledger.balance("peer-1").unwrap();
    }

    #[test]
    fn near_max_supply_mint_approaches_zero() {
        let dir = tempdir().unwrap();
        let ledger = Arc::new(CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap());
        let max_supply = DEFAULT_MAX_SUPPLY_UCR;
        let engine = AcceptanceRewardEngine::new(Arc::clone(&ledger), max_supply, 1_000_000);

        // Set total_issued to 99% of max supply.
        *engine.total_issued_ucr.lock() = max_supply * 99 / 100;

        let mint = engine
            .reward_acceptance("peer-1", 0.9, 0.5, "work-1")
            .unwrap();

        // At 99% supply, logarithmic rate ≈ 0.007 — mint should be a tiny fraction of epoch_target_ucr.
        assert!(
            mint < 10_000,
            "near max supply, mint must be very small (got {mint})"
        );
    }

    #[test]
    fn reward_does_not_affect_governance_weight() {
        use urace_authority::GovernanceGuard;

        let dir = tempdir().unwrap();
        let (_, engine) = make_engine(dir.path());

        engine
            .reward_acceptance("peer-1", 0.9, 0.5, "work-1")
            .unwrap();

        let t = 9_999_999u64;
        let result = GovernanceGuard::check_path("authority", None, t, None);
        assert!(
            result.is_err(),
            "authority path must remain protected regardless of UCR balance"
        );
    }

    // ── Wave 9 (ECO-SPEC-1): compute_entitlement tests ──────────────────────

    #[test]
    fn compute_entitlement_positive_delta_issues_entitlement() {
        let dir = tempdir().unwrap();
        let (_, engine) = make_engine(dir.path());

        let ent = engine
            .compute_entitlement("peer-ent", 500, "work-1", 7, "auth-A")
            .expect("positive score_delta must yield Some(EconomicEntitlement)");

        assert_eq!(ent.account_id, "peer-ent");
        assert!(ent.amount_units > 0);
        assert_eq!(ent.epoch, 7);
        assert!(ent.authority_ref.contains("work-1"));
        // Verify the entitlement_id is a UUID v7 (36 chars, version nibble '7').
        assert_eq!(ent.entitlement_id.len(), 36);
        assert_eq!(ent.entitlement_id.chars().nth(14), Some('7'));
    }

    #[test]
    fn compute_entitlement_zero_or_negative_delta_returns_none() {
        let dir = tempdir().unwrap();
        let (_, engine) = make_engine(dir.path());

        assert!(engine
            .compute_entitlement("peer-ent", 0, "work-zero", 0, "auth-A")
            .is_none());
        assert!(engine
            .compute_entitlement("peer-ent", -5, "work-neg", 0, "auth-A")
            .is_none());
    }

    #[test]
    fn compute_entitlement_has_no_side_effects() {
        let dir = tempdir().unwrap();
        let (ledger, engine) = make_engine(dir.path());

        let total_before = *engine.total_issued_ucr.lock();
        let bal_before = ledger.balance("peer-ent").unwrap_or(0);

        let ent = engine.compute_entitlement("peer-ent", 100, "work-ns", 0, "auth-A");
        assert!(ent.is_some());

        // No native token minted — counter and balance unchanged.
        assert_eq!(*engine.total_issued_ucr.lock(), total_before);
        assert_eq!(ledger.balance("peer-ent").unwrap_or(0), bal_before);
    }

    // ── M41 — epoch supply cap enforcement ──────────────────────────────────

    #[test]
    fn reward_acceptance_blocked_at_epoch_cap() {
        let dir = tempdir().unwrap();
        let ledger = Arc::new(CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap());
        // epoch_supply_cap = 100 — small cap; epoch_target_ucr kept at 1_000_000 for emission scaling.
        let engine =
            AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000)
                .with_epoch_supply_cap(100);

        // Pre-fill total_issued right at the cap so any further mint is blocked.
        *engine.total_issued_ucr.lock() = 100;

        let mint = engine
            .reward_acceptance("peer-cap", 0.9, 0.5, "work-cap")
            .unwrap();

        assert_eq!(
            mint, 0,
            "reward_acceptance must return 0 when epoch cap is reached"
        );
        assert_eq!(
            ledger.balance("peer-cap").unwrap(),
            0,
            "no credit must be issued when epoch cap is reached"
        );
    }

    #[test]
    fn compute_entitlement_blocked_at_epoch_cap() {
        let dir = tempdir().unwrap();
        let ledger = Arc::new(CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap());
        // epoch_supply_cap = 100 — small cap; emission scaling unaffected.
        let engine =
            AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000)
                .with_epoch_supply_cap(100);

        // Pre-fill total_issued right at the cap.
        *engine.total_issued_ucr.lock() = 100;

        let ent = engine.compute_entitlement("peer-cap-ent", 500, "work-cap", 1, "auth-cap");
        assert!(
            ent.is_none(),
            "compute_entitlement must return None when epoch supply cap is reached"
        );
    }

    // ── Peg guard tests ──────────────────────────────────────────────────────

    #[test]
    fn zero_peg_rate_blocks_mint() {
        let dir = tempdir().unwrap();
        let ledger = Arc::new(CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap());
        let engine =
            AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000)
                .with_peg_rates(0, 0); // both rails unconfigured

        let err = engine
            .reward_acceptance("peer-peg", 0.9, 0.5, "work-peg")
            .unwrap_err();
        assert!(matches!(err, RewardError::ZeroPegRate), "got: {err:?}");
        assert_eq!(ledger.balance("peer-peg").unwrap_or(0), 0);
    }

    #[test]
    fn nonzero_lightning_peg_allows_mint() {
        let dir = tempdir().unwrap();
        let (_ledger, engine) = make_engine(dir.path());
        let engine = engine.with_peg_rates(5, 0); // Lightning configured, EVM not
        let mint = engine
            .reward_acceptance("peer-peg2", 0.9, 0.5, "work-peg2")
            .unwrap();
        assert!(mint > 0);
    }

    #[test]
    fn nonzero_stablecoin_peg_allows_mint() {
        let dir = tempdir().unwrap();
        let (ledger, engine) = make_engine(dir.path());
        let engine = engine.with_peg_rates(0, 100); // EVM configured, Lightning not
        let mint = engine
            .reward_acceptance("peer-peg3", 0.9, 0.5, "work-peg3")
            .unwrap();
        assert!(mint > 0);
        let _ = ledger;
    }

    // ── Genesis pool seeding tests ───────────────────────────────────────────

    #[test]
    fn genesis_pool_seeded_on_first_mint() {
        let dir = tempdir().unwrap();
        let ledger = Arc::new(CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap());
        let engine =
            AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000)
                .with_genesis_pool(500_000);

        engine
            .reward_acceptance("peer-gen", 0.9, 0.5, "work-gen")
            .unwrap();
        assert_eq!(ledger.balance("genesis").unwrap_or(0), 500_000);
    }

    #[test]
    fn genesis_pool_seeded_only_once() {
        let dir = tempdir().unwrap();
        let ledger = Arc::new(CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap());
        let engine =
            AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000)
                .with_genesis_pool(100);

        engine
            .reward_acceptance("peer-gen2", 0.9, 0.5, "work-gen2")
            .unwrap();
        engine
            .reward_acceptance("peer-gen2", 0.95, 0.5, "work-gen3")
            .unwrap();
        // Genesis credited exactly once — not again on second mint.
        assert_eq!(ledger.balance("genesis").unwrap_or(0), 100);
    }

    #[test]
    fn zero_genesis_pool_does_not_seed() {
        let dir = tempdir().unwrap();
        let (ledger, engine) = make_engine(dir.path()); // genesis_pool_units = 0 by default
        engine
            .reward_acceptance("peer-gen3", 0.9, 0.5, "work-gen4")
            .unwrap();
        assert_eq!(ledger.balance("genesis").unwrap_or(0), 0);
    }

    // ── Pool backing invariant tests ─────────────────────────────────────────

    #[test]
    fn reward_acceptance_blocked_when_pool_underfunded() {
        let dir = tempdir().unwrap();
        let ledger = Arc::new(CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap());
        // pool_balance=0, peg_rate=1 → any new issuance violates backing
        let engine =
            AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000)
                .with_pool_balance(0)
                .with_peg_rates(1, 0);
        // pool_balance=0 means unchecked (0 disables the guard) — set a tiny pool instead
        drop(engine);

        let ledger2 = Arc::new(CreditLedger::open(dir.path().join("credit2.jsonl"), KEY).unwrap());
        // pool_balance=1, peg_rate=1 → capacity=1 UCR base unit; first emission > 1 → blocked
        let engine2 =
            AcceptanceRewardEngine::new(Arc::clone(&ledger2), DEFAULT_MAX_SUPPLY_UCR, 1_000_000)
                .with_pool_balance(1)
                .with_peg_rates(1, 0);

        let mint = engine2
            .reward_acceptance("peer-pb", 0.9, 0.5, "work-pb")
            .unwrap();
        // Emission >> 1 base unit, so pool backing cannot cover it.
        assert_eq!(
            mint, 0,
            "reward must be suppressed when pool cannot back the emission"
        );
        assert_eq!(ledger2.balance("peer-pb").unwrap_or(0), 0);
    }

    #[test]
    fn reward_acceptance_allowed_when_pool_sufficiently_funded() {
        let dir = tempdir().unwrap();
        let ledger = Arc::new(CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap());
        // Large pool — backing is not a constraint
        let engine =
            AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000)
                .with_pool_balance(u64::MAX / 2)
                .with_peg_rates(1, 0);

        let mint = engine
            .reward_acceptance("peer-pb2", 0.9, 0.5, "work-pb2")
            .unwrap();
        assert!(
            mint > 0,
            "reward must proceed when pool is sufficiently funded"
        );
    }

    /// SEC-5 (ECO-01): credit must not be issued when APS acceptance fails
    /// (quality_score <= baseline_score means APS rejects the work).
    #[test]
    fn test_no_credit_before_acceptance() {
        let dir = tempdir().unwrap();
        let (ledger, engine) = make_engine(dir.path());

        // Case 1: quality equals baseline — no acceptance, no credit.
        let mint = engine
            .reward_acceptance("peer-aps", 0.5, 0.5, "work-aps-eq")
            .unwrap();
        assert_eq!(mint, 0, "equal quality/baseline must yield zero credit");
        assert_eq!(ledger.balance("peer-aps").unwrap(), 0);

        // Case 2: quality below baseline — APS rejects, no credit.
        let mint = engine
            .reward_acceptance("peer-aps", 0.3, 0.8, "work-aps-neg")
            .unwrap();
        assert_eq!(mint, 0, "quality below baseline must yield zero credit");
        assert_eq!(ledger.balance("peer-aps").unwrap(), 0);

        // Case 3: quality above baseline — APS accepts, credit is issued.
        let mint = engine
            .reward_acceptance("peer-aps", 0.9, 0.5, "work-aps-pos")
            .unwrap();
        assert!(
            mint > 0,
            "quality above baseline must issue credit after acceptance"
        );
        assert_eq!(ledger.balance("peer-aps").unwrap(), mint as i64);
    }

    // ── with_volume: volume-scaled supply cap in compute_entitlement ──────────

    #[test]
    fn compute_entitlement_uses_volume_scaled_cap() {
        let dir = tempdir().unwrap();
        let ledger = Arc::new(CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap());
        // With a large volume, the effective cap is volume × 10 = 100_000.
        let engine_vol =
            AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000)
                .with_volume(10_000);
        // With zero volume, the effective cap is DEFAULT_MAX_SUPPLY_UCR.
        let engine_no_vol =
            AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000);

        let ent_vol = engine_vol.compute_entitlement("peer-vol", 100, "work-v", 0, "auth");
        let ent_no_vol =
            engine_no_vol.compute_entitlement("peer-no-vol", 100, "work-nv", 0, "auth");

        assert!(
            ent_vol.is_some(),
            "positive delta must yield entitlement with volume"
        );
        assert!(
            ent_no_vol.is_some(),
            "positive delta must yield entitlement without volume"
        );
    }

    #[test]
    fn with_volume_zero_falls_back_to_max_supply() {
        let dir = tempdir().unwrap();
        let (_, engine) = make_engine(dir.path());
        // volume=0 → backward-compat fallback to max_supply_ucr — must not suppress entitlement.
        let engine = engine.with_volume(0);
        let ent = engine.compute_entitlement("peer-fb", 50, "work-fb", 0, "auth");
        assert!(ent.is_some());
    }

    // ── R4-d: weighted-reward dust redistribution ────────────────────────────

    #[test]
    fn weighted_reward_sum_equals_total_mint() {
        // Verify sum(payouts) == total_mint for non-divisible cases.
        // We bypass reward_acceptance_weighted (which uses the log emission curve) by
        // unit-testing the redistribution logic directly on the payout vector.

        // Helper: apply the dust-redistribution algorithm to a list of (id, floored_share) pairs
        // and return the adjusted payouts.
        fn redistribute(total_mint: u128, weights: &[(&str, u64)]) -> Vec<u128> {
            let total_weight: u64 = weights.iter().map(|(_, w)| w).sum();
            let mut payouts: Vec<u128> = weights
                .iter()
                .map(|(_, w)| (total_mint * (*w as u128)) / (total_weight as u128))
                .collect();
            let total_paid: u128 = payouts.iter().sum();
            let mut dust = total_mint.saturating_sub(total_paid);
            if dust > 0 {
                let mut sorted_indices: Vec<usize> = (0..payouts.len()).collect();
                sorted_indices.sort_by_key(|&i| weights[i].0);
                for &idx in sorted_indices.iter() {
                    if dust == 0 {
                        break;
                    }
                    payouts[idx] = payouts[idx].saturating_add(1);
                    dust -= 1;
                }
            }
            payouts
        }

        // Case 1: total_mint=7 with 3 publishers of equal weight (non-divisible: 7/3=2 each, dust=1).
        let weights_equal = [("alice", 1u64), ("bob", 1u64), ("carol", 1u64)];
        let payouts = redistribute(7, &weights_equal);
        assert_eq!(
            payouts.iter().sum::<u128>(),
            7,
            "sum must equal total_mint=7 for equal weights"
        );

        // Case 2: total_mint=10 with 3 unequal weights (5000+3000+2000 bps).
        let weights_bps = [
            ("peer-a", 5000u64),
            ("peer-b", 3000u64),
            ("peer-c", 2000u64),
        ];
        let payouts2 = redistribute(10, &weights_bps);
        assert_eq!(
            payouts2.iter().sum::<u128>(),
            10,
            "sum must equal total_mint=10 for bps weights"
        );

        // Case 3: total_mint=1 with 3 publishers — only one gets the unit.
        let payouts3 = redistribute(1, &weights_equal);
        assert_eq!(
            payouts3.iter().sum::<u128>(),
            1,
            "sum must equal total_mint=1"
        );
        assert_eq!(
            payouts3.iter().filter(|&&p| p > 0).count(),
            1,
            "exactly one publisher receives the unit"
        );

        // Case 4: total_mint=0 — no dust, all payouts zero.
        let payouts4 = redistribute(0, &weights_equal);
        assert_eq!(
            payouts4.iter().sum::<u128>(),
            0,
            "sum must equal total_mint=0"
        );

        // Case 5: total_mint=100 exactly divisible by 4 equal weights — no dust.
        let weights4 = [("p1", 1u64), ("p2", 1u64), ("p3", 1u64), ("p4", 1u64)];
        let payouts5 = redistribute(100, &weights4);
        assert_eq!(payouts5.iter().sum::<u128>(), 100);
        assert!(
            payouts5.iter().all(|&p| p == 25),
            "equal weights on divisible total must produce equal payouts"
        );
    }

    fn mp_weights(pairs: &[(&str, u16)]) -> Vec<Weight> {
        pairs
            .iter()
            .map(|(id, bps)| Weight {
                contributor_id: (*id).to_string(),
                weight_bps: *bps,
            })
            .collect()
    }

    #[test]
    fn multiparty_mints_and_splits() {
        let dir = tempdir().unwrap();
        let (ledger, engine) = make_engine(dir.path());
        let mut pledger = PayoutIdempotencyLedger::new();
        let weights = mp_weights(&[("alice", 6_000), ("bob", 4_000)]);
        let minted = engine
            .reward_acceptance_multiparty(
                &mut pledger,
                &weights,
                "verifier",
                0.9,
                0.5,
                "work-mp",
                42,
            )
            .unwrap();
        assert!(minted > 0);
        let ba = ledger.balance("alice").unwrap() as u128;
        let bb = ledger.balance("bob").unwrap() as u128;
        assert_eq!(ba + bb, minted);
        assert!(ba >= bb);
    }

    #[test]
    fn multiparty_rejects_self_approval() {
        let dir = tempdir().unwrap();
        let (_ledger, engine) = make_engine(dir.path());
        let mut pledger = PayoutIdempotencyLedger::new();
        let weights = mp_weights(&[("alice", 10_000)]);
        let err = engine
            .reward_acceptance_multiparty(
                &mut pledger,
                &weights,
                "alice",
                0.9,
                0.5,
                "work-self",
                1,
            )
            .unwrap_err();
        match err {
            RewardError::MultiPartyPayout(s) => assert!(s.contains("self-approval")),
            other => panic!("expected MultiPartyPayout, got {other:?}"),
        }
    }

    #[test]
    fn multiparty_idempotent_on_replay() {
        let dir = tempdir().unwrap();
        let (_ledger, engine) = make_engine(dir.path());
        let mut pledger = PayoutIdempotencyLedger::new();
        let weights = mp_weights(&[("a", 5_000), ("b", 5_000)]);
        let first = engine
            .reward_acceptance_multiparty(
                &mut pledger,
                &weights,
                "v",
                0.9,
                0.5,
                "work-dup",
                7,
            )
            .unwrap();
        assert!(first > 0);
        let err = engine
            .reward_acceptance_multiparty(
                &mut pledger,
                &weights,
                "v",
                0.9,
                0.5,
                "work-dup",
                7,
            )
            .unwrap_err();
        match err {
            RewardError::MultiPartyPayout(s) => assert!(s.contains("already settled")),
            other => panic!("expected MultiPartyPayout, got {other:?}"),
        }
    }

    #[test]
    fn multiparty_weight_sum_enforced() {
        let dir = tempdir().unwrap();
        let (_ledger, engine) = make_engine(dir.path());
        let mut pledger = PayoutIdempotencyLedger::new();
        let weights = mp_weights(&[("a", 4_000), ("b", 4_000)]);
        let err = engine
            .reward_acceptance_multiparty(
                &mut pledger,
                &weights,
                "v",
                0.9,
                0.5,
                "work-sum",
                3,
            )
            .unwrap_err();
        assert!(matches!(err, RewardError::MultiPartyPayout(_)));
    }

    #[test]
    fn multiparty_degenerate_single_contributor_equivalent() {
        let dir = tempdir().unwrap();
        let (ledger, engine) = make_engine(dir.path());
        let mut pledger = PayoutIdempotencyLedger::new();
        let weights = mp_weights(&[("solo", 10_000)]);
        let minted = engine
            .reward_acceptance_multiparty(
                &mut pledger,
                &weights,
                "v",
                0.9,
                0.5,
                "work-solo",
                9,
            )
            .unwrap();
        assert_eq!(ledger.balance("solo").unwrap() as u128, minted);
    }
}
