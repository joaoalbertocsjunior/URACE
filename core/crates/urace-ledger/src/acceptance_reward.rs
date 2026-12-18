use parking_lot::Mutex;
use std::sync::Arc;

use crate::credit_ledger::CreditLedger;
use crate::tokenomics::within_epoch_supply_cap;
use urace_economics::{
    log_emission_amount, EconomicEntitlement, EntitlementReason, MINT_MIN_SCORE_DELTA,
    BASE_REWARD_PER_SCORE_DELTA,
};

#[derive(Debug, thiserror::Error)]
pub enum RewardError {
    #[error("ledger error: {0}")]
    Ledger(String),
    #[error("peer cap exceeded for peer '{0}'")]
    PeerCapExceeded(String),
}

pub struct AcceptanceRewardEngine {
    credit_ledger: Arc<CreditLedger>,
    total_issued_ucr: Arc<Mutex<u128>>,
    max_supply_ucr: u128,
    epoch_target_ucr: u128,
    /// Hard cap on total UCR issued in the current epoch (base units). `0` = uncapped.
    epoch_supply_cap: u128,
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
        }
    }

    /// Set the epoch supply cap (base units). `0` leaves the engine uncapped.
    pub fn with_epoch_supply_cap(mut self, cap: u128) -> Self {
        self.epoch_supply_cap = cap;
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
        let scaled_delta = (score_delta.unsigned_abs() as u64)
            .saturating_mul(BASE_REWARD_PER_SCORE_DELTA) as i64;
        let amount = log_emission_amount(scaled_delta, total_issued, self.max_supply_ucr);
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
            EntitlementReason::ContributionReward {
                score_delta,
            },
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

        self.credit_ledger
            .credit(peer_id, mint_amount as i64, "acceptance_reward", Some(work_id))
            .map_err(|e| {
                if e.to_string().contains("peer cap") {
                    RewardError::PeerCapExceeded(peer_id.to_owned())
                } else {
                    RewardError::Ledger(e.to_string())
                }
            })?;

        *self.total_issued_ucr.lock() += mint_amount;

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

        let mut total_credited: u128 = 0;
        for (peer_id, weight) in publisher_weights {
            let share = (total_mint * (*weight as u128)) / (total_weight as u128);
            if share == 0 {
                continue;
            }
            self.credit_ledger
                .credit(peer_id, share as i64, "acceptance_reward_weighted", Some(work_id))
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credit_ledger::CreditLedger;
    use tempfile::tempdir;
    use urace_economics::DEFAULT_MAX_SUPPLY_UCR;

    const KEY: [u8; 32] = *b"acceptance-reward-test-key------";

    fn make_engine(tmp_path: &std::path::Path) -> (Arc<CreditLedger>, AcceptanceRewardEngine) {
        let ledger = Arc::new(
            CreditLedger::open(tmp_path.join("credit.jsonl"), KEY).unwrap(),
        );
        let engine = AcceptanceRewardEngine::new(
            Arc::clone(&ledger),
            DEFAULT_MAX_SUPPLY_UCR,
            1_000_000,
        );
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
        let ledger = Arc::new(
            CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap(),
        );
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
        let ledger = Arc::new(
            CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap(),
        );
        // epoch_supply_cap = 100 — small cap; epoch_target_ucr kept at 1_000_000 for emission scaling.
        let engine = AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000)
            .with_epoch_supply_cap(100);

        // Pre-fill total_issued right at the cap so any further mint is blocked.
        *engine.total_issued_ucr.lock() = 100;

        let mint = engine
            .reward_acceptance("peer-cap", 0.9, 0.5, "work-cap")
            .unwrap();

        assert_eq!(mint, 0, "reward_acceptance must return 0 when epoch cap is reached");
        assert_eq!(
            ledger.balance("peer-cap").unwrap(),
            0,
            "no credit must be issued when epoch cap is reached"
        );
    }

    #[test]
    fn compute_entitlement_blocked_at_epoch_cap() {
        let dir = tempdir().unwrap();
        let ledger = Arc::new(
            CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap(),
        );
        // epoch_supply_cap = 100 — small cap; emission scaling unaffected.
        let engine = AcceptanceRewardEngine::new(Arc::clone(&ledger), DEFAULT_MAX_SUPPLY_UCR, 1_000_000)
            .with_epoch_supply_cap(100);

        // Pre-fill total_issued right at the cap.
        *engine.total_issued_ucr.lock() = 100;

        let ent = engine.compute_entitlement("peer-cap-ent", 500, "work-cap", 1, "auth-cap");
        assert!(
            ent.is_none(),
            "compute_entitlement must return None when epoch supply cap is reached"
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
        assert!(mint > 0, "quality above baseline must issue credit after acceptance");
        assert_eq!(ledger.balance("peer-aps").unwrap(), mint as i64);
    }
}
