//! Set-level equity pricing and proportional payment distribution.
//!
//! `SetEquityLedger` prices a `FeatureSet` as the sum of its constituent
//! atom borrow prices and distributes a payment across all atom owners
//! proportionally, weighted equally per atom then by equity within each atom.
//!
//! ## Anti-manipulation floor
//! If a declared atom price is below 10% of the live market clearing price,
//! it is floored to 90% of market. This prevents colluding owners from
//! artificially deflating a set's apparent cost.

use std::sync::Arc;

use dashmap::DashMap;
use thiserror::Error;

use crate::fair_quote::{DeprecationState, FairQuote, FairQuoteContext, FAIR_QUOTE_SCHEMA_VERSION};
use crate::feature_equity::{FeatureEquityLedger, ReassemblyKey};
use crate::feature_set::FeatureSet;
use urace_settlement::payment_proof::PaymentProof;
use urace_work::work_market::WorkMarket;

/// Events emitted by the exchange layer for downstream listeners.
#[derive(Debug, Clone)]
pub enum ExchangeEvent {
    FeatureBorrowed {
        tags: Vec<String>,
    },
    /// E7 — emitted after a Required-rail paid borrow settles (non-bypass proof).
    /// Downstream listeners (`PaidBuyerRegistry` in `urace-economics`) record
    /// a per-user ban against each atom so future MetaOnly re-mints of the
    /// same feature by the same user are refused as laundering.
    BorrowSettled {
        borrower_id: String,
        atom_ids: Vec<String>,
    },
}

#[derive(Debug, Error)]
pub enum SetBorrowError {
    #[error("failed to borrow atom {atom_id}: {reason}")]
    AtomBorrowFailed { atom_id: String, reason: String },
    #[error("payment distribution failed after successful borrow")]
    PaymentDistributionFailed,
    /// PR-C: declared price exceeds the 10% executor median ceiling.
    #[error("borrow price {price} for atom {atom_id} exceeds executor median ceiling {ceiling}")]
    CeilingExceeded {
        atom_id: String,
        price: u64,
        ceiling: u64,
    },
    /// PR-D: atom is force-deprecated; borrowing is not permitted.
    #[error("atom {atom_id} is force-deprecated and cannot be borrowed")]
    DeprecatedFeature { atom_id: String },
    /// PR-A: payment proof missing or invalid — borrow blocked.
    #[error("borrow rejected: payment not verified — {reason}")]
    PaymentNotVerified { reason: String },
}

/// Default borrow price (UCR) when no declared price or market data exists.
const DEFAULT_ATOM_BORROW_PRICE: u64 = 1_000;

/// PR-C: borrow price ceiling as a fraction of the executor cost reference.
///
/// Distinct from the 10%-of-market anti-manipulation *floor* threshold used below.
/// This ceiling caps the absolute borrow price at 10% of median executor cost.
const EXECUTOR_MEDIAN_CEILING_FRACTION: f64 = 0.10;

pub struct SetEquityLedger {
    pub atom_ledger: Arc<FeatureEquityLedger>,
    pub market: Arc<WorkMarket>,
    /// atom_id → declared borrow price in UCR.
    declared_prices: DashMap<String, u64>,
    /// atom_id → capability string (needed to query market clearing price).
    atom_capabilities: DashMap<String, String>,
    /// Optional broadcast channel for exchange events.
    event_tx: Option<tokio::sync::broadcast::Sender<ExchangeEvent>>,
    /// Set of force-deprecated atom IDs — borrow requests for these are rejected.
    deprecated_atoms: DashMap<String, ()>,
}

impl SetEquityLedger {
    pub fn new(atom_ledger: Arc<FeatureEquityLedger>, market: Arc<WorkMarket>) -> Self {
        Self {
            atom_ledger,
            market,
            declared_prices: DashMap::new(),
            atom_capabilities: DashMap::new(),
            event_tx: None,
            deprecated_atoms: DashMap::new(),
        }
    }

    /// Construct a `SetEquityLedger` with an event broadcast sender.
    pub fn with_event_sender(
        atom_ledger: Arc<FeatureEquityLedger>,
        market: Arc<WorkMarket>,
        tx: tokio::sync::broadcast::Sender<ExchangeEvent>,
    ) -> Self {
        Self {
            atom_ledger,
            market,
            declared_prices: DashMap::new(),
            atom_capabilities: DashMap::new(),
            event_tx: Some(tx),
            deprecated_atoms: DashMap::new(),
        }
    }

    /// Mark an atom as force-deprecated; borrow_set will reject it henceforth.
    pub fn mark_deprecated(&self, atom_id: &str) {
        self.deprecated_atoms.insert(atom_id.to_owned(), ());
    }

    /// Whether an atom has been force-deprecated.
    pub fn is_deprecated(&self, atom_id: &str) -> bool {
        self.deprecated_atoms.contains_key(atom_id)
    }

    /// Register the capability string for an atom so market prices can be queried.
    pub fn register_atom_capability(&self, atom_id: &str, capability: &str) {
        self.atom_capabilities
            .insert(atom_id.to_owned(), capability.to_owned());
    }

    /// Set the declared borrow price for an atom.
    pub fn set_declared_price(&self, atom_id: &str, price_ucr: u64) {
        self.declared_prices.insert(atom_id.to_owned(), price_ucr);
    }

    /// Borrow price for a single atom, with anti-manipulation floor and PR-C ceiling applied.
    ///
    /// Anti-manipulation floor: if the declared price is below 10% of the live market
    /// clearing price, it is floored to 90% of market to block bundle-discount manipulation.
    ///
    /// PR-C ceiling: after the floor is applied, the price is clamped so it cannot exceed
    /// `EXECUTOR_MEDIAN_CEILING_FRACTION` (10%) of the median executor cost reference derived
    /// from recent bids. When no market data exists, the price passes through unclamped.
    pub fn atom_borrow_price(&self, atom_id: &str) -> u64 {
        let declared = self
            .declared_prices
            .get(atom_id)
            .map(|p| *p)
            .unwrap_or(DEFAULT_ATOM_BORROW_PRICE);

        // PR-C: apply executor median ceiling to the declared price first.
        // The ceiling caps how high a declared price can go; it must not suppress the
        // anti-manipulation floor applied below (floor is a hard minimum).
        let after_ceiling = if let Some(cap) = self.atom_capabilities.get(atom_id) {
            if let Some(median) = self.market.median_executor_cost(cap.as_str()) {
                let ceiling = (median as f64 * EXECUTOR_MEDIAN_CEILING_FRACTION) as u64;
                if ceiling > 0 {
                    declared.min(ceiling)
                } else {
                    declared
                }
            } else {
                declared
            }
        } else {
            declared
        };

        // Anti-manipulation floor: if the declared price (post-ceiling) is below 10% of the live
        // market clearing price, floor it to 90% of market to block bundle-discount manipulation.
        // The floor is a hard minimum and always wins over the ceiling.
        if let Some(cap) = self.atom_capabilities.get(atom_id) {
            if let Some(market_f) = self.market.market_clearing_price(cap.as_str()) {
                let market_ucr = market_f as u64;
                if market_ucr > 0 {
                    let threshold = market_ucr / 10; // 10% of market
                    let floor = market_ucr * 9 / 10; // 90% of market
                    if after_ceiling < threshold {
                        return floor;
                    }
                }
            }
        }

        after_ceiling
    }

    /// Validate that a declared price does not exceed the PR-C ceiling before registration.
    ///
    /// Returns `Err(SetBorrowError::CeilingExceeded)` when the price violates the ceiling.
    /// When no market data is available the price is accepted without restriction.
    pub fn check_price_ceiling(&self, atom_id: &str, price_ucr: u64) -> Result<(), SetBorrowError> {
        let cap = match self.atom_capabilities.get(atom_id) {
            Some(c) => c.clone(),
            None => return Ok(()),
        };
        let median = match self.market.median_executor_cost(cap.as_str()) {
            Some(m) if m > 0 => m as u64,
            _ => return Ok(()),
        };
        let ceiling = (median as f64 * EXECUTOR_MEDIAN_CEILING_FRACTION) as u64;
        if price_ucr > ceiling {
            return Err(SetBorrowError::CeilingExceeded {
                atom_id: atom_id.to_owned(),
                price: price_ucr,
                ceiling,
            });
        }
        Ok(())
    }

    /// Build the canonical `FairQuote` for a single atom.
    ///
    /// The ledger supplies three ledger-derived axes — `base_price_ucr`
    /// (via `atom_borrow_price`), `anti_manip_floor_applied`,
    /// `executor_median_ceiling_applied` — and overrides `deprecation_state`
    /// to `Force` when the atom is marked deprecated. The remaining 14 axes
    /// are copied verbatim from `ctx`.
    pub fn atom_fair_quote(&self, atom_id: &str, ctx: &FairQuoteContext) -> FairQuote {
        let declared = self
            .declared_prices
            .get(atom_id)
            .map(|p| *p)
            .unwrap_or(DEFAULT_ATOM_BORROW_PRICE);

        let (ceiling_fired, after_ceiling) = if let Some(cap) = self.atom_capabilities.get(atom_id)
        {
            if let Some(median) = self.market.median_executor_cost(cap.as_str()) {
                let ceiling = (median as f64 * EXECUTOR_MEDIAN_CEILING_FRACTION) as u64;
                if ceiling > 0 && declared > ceiling {
                    (true, ceiling)
                } else {
                    (false, declared)
                }
            } else {
                (false, declared)
            }
        } else {
            (false, declared)
        };

        let (floor_fired, final_price) = if let Some(cap) = self.atom_capabilities.get(atom_id) {
            if let Some(market_f) = self.market.market_clearing_price(cap.as_str()) {
                let market_ucr = market_f as u64;
                if market_ucr > 0 {
                    let threshold = market_ucr / 10;
                    let floor = market_ucr * 9 / 10;
                    if after_ceiling < threshold {
                        (true, floor)
                    } else {
                        (false, after_ceiling)
                    }
                } else {
                    (false, after_ceiling)
                }
            } else {
                (false, after_ceiling)
            }
        } else {
            (false, after_ceiling)
        };

        let deprecation_state = if self.is_deprecated(atom_id) {
            DeprecationState::Force
        } else {
            ctx.deprecation_state
        };

        FairQuote {
            schema_version: FAIR_QUOTE_SCHEMA_VERSION,
            base_price_ucr: final_price,
            evidence_grade: ctx.evidence_grade,
            composition_depth: ctx.composition_depth,
            economy_scope: ctx.economy_scope,
            settlement_rail: ctx.settlement_rail,
            relay_hops: ctx.relay_hops,
            mint_vesting_unvested_pct: ctx.mint_vesting_unvested_pct,
            subsidy_phase: ctx.subsidy_phase,
            drift_bond_state: ctx.drift_bond_state,
            anti_manip_floor_applied: floor_fired,
            executor_median_ceiling_applied: ceiling_fired,
            burn_supply_delta_bps: ctx.burn_supply_delta_bps,
            peg_rate_drift_bps: ctx.peg_rate_drift_bps,
            equity_concentration_bps: ctx.equity_concentration_bps,
            dust_redistribution_units: ctx.dust_redistribution_units,
            sybil_weight_bps: ctx.sybil_weight_bps,
            deprecation_state,
            time_delta_epochs: ctx.time_delta_epochs,
        }
    }

    /// Build one `FairQuote` per atom in `set`. Preserves atom order.
    pub fn set_fair_quote(&self, set: &FeatureSet, ctx: &FairQuoteContext) -> Vec<FairQuote> {
        set.atom_ids
            .iter()
            .map(|id| self.atom_fair_quote(id, ctx))
            .collect()
    }

    /// Total borrow price for a set: sum of each atom's borrow price.
    pub fn set_borrow_price(&self, set: &FeatureSet) -> u64 {
        set.atom_ids
            .iter()
            .map(|id| self.atom_borrow_price(id))
            .sum()
    }

    /// Atomically borrow all atoms in a set for `borrower_id`.
    ///
    /// A `PaymentProof` must be provided. Bypass variants (`SystemicRelease`, `Solo`) skip
    /// the real-rail check; real-rail proofs are validated against the set's total borrow
    /// price at `peg_rate` satoshis/units before any equity is acquired.
    ///
    /// Attempts `acquire()` on each atom in declaration order. On any failure,
    /// all previously acquired atoms are released in reverse order before
    /// returning `AtomBorrowFailed`. On full success, returns one `ReassemblyKey`
    /// per atom and records the proportional payment split.
    pub fn borrow_set(
        &self,
        set: &FeatureSet,
        borrower_id: &str,
        proof: &PaymentProof,
        peg_rate: u64,
    ) -> Result<Vec<ReassemblyKey>, SetBorrowError> {
        const BORROW_UNITS: u64 = 100; // 1 bp — minimum meaningful borrow

        // Reject before any acquisition if any atom in the set is force-deprecated.
        for atom_id in &set.atom_ids {
            if self.deprecated_atoms.contains_key(atom_id.as_str()) {
                return Err(SetBorrowError::DeprecatedFeature {
                    atom_id: atom_id.clone(),
                });
            }
        }

        // PR-A: verify payment proof before acquiring any equity.
        if !proof.is_bypass() {
            let total_price = self.set_borrow_price(set);
            let required = total_price.saturating_mul(peg_rate);
            let paid = proof.amount_in_rail_units();
            if paid < required {
                return Err(SetBorrowError::PaymentNotVerified {
                    reason: format!(
                        "proof {} paid {} rail units, required {} ({} UCR × {} rate)",
                        proof.proof_id(),
                        paid,
                        required,
                        total_price,
                        peg_rate
                    ),
                });
            }
        }

        let mut acquired: Vec<(String, ReassemblyKey)> = Vec::new();

        for atom_id in &set.atom_ids {
            match self.atom_ledger.acquire(atom_id, borrower_id, BORROW_UNITS) {
                Ok(key) => acquired.push((atom_id.clone(), key)),
                Err(e) => {
                    // Rollback in reverse acquisition order.
                    for (prev_atom_id, _) in acquired.iter().rev() {
                        if let Err(rel_err) =
                            self.atom_ledger
                                .release(prev_atom_id, borrower_id, BORROW_UNITS)
                        {
                            tracing::warn!(
                                "borrow_set rollback: release failed for atom {prev_atom_id}: {rel_err}"
                            );
                        }
                    }
                    return Err(SetBorrowError::AtomBorrowFailed {
                        atom_id: atom_id.clone(),
                        reason: e.to_string(),
                    });
                }
            }
        }

        // Record proportional split (actual UCR transfer handled by settlement layer).
        let total_price = self.set_borrow_price(set);
        let _splits = self.proportional_split_for_set(set, total_price);

        if let Some(tx) = &self.event_tx {
            let tags: Vec<String> = set
                .atom_ids
                .iter()
                .map(|id| {
                    self.atom_capabilities
                        .get(id.as_str())
                        .map(|c| c.clone())
                        .unwrap_or_else(|| id.clone())
                })
                .collect();
            let _ = tx.send(ExchangeEvent::FeatureBorrowed { tags });
            // E7: paid borrow (non-bypass proof) → record for PaidBuyerRegistry.
            if !proof.is_bypass() {
                let _ = tx.send(ExchangeEvent::BorrowSettled {
                    borrower_id: borrower_id.to_owned(),
                    atom_ids: set.atom_ids.clone(),
                });
            }
        }

        Ok(acquired.into_iter().map(|(_, k)| k).collect())
    }

    /// Distribute `total_amount` UCR proportionally across all atom owners.
    ///
    /// Each atom receives an equal share (1/N of total). Within each atom,
    /// the share is distributed to equity holders by their basis-point weight.
    /// The last atom absorbs any rounding remainder at the atom-level split.
    pub fn proportional_split_for_set(
        &self,
        set: &FeatureSet,
        total_amount: u64,
    ) -> Vec<(String, u64)> {
        let n = set.atom_ids.len() as u64;
        if n == 0 || total_amount == 0 {
            return vec![];
        }

        let atom_share = total_amount / n;
        let mut result: Vec<(String, u64)> = Vec::new();
        let mut total_distributed: u64 = 0;

        for (i, atom_id) in set.atom_ids.iter().enumerate() {
            let share = if i == set.atom_ids.len() - 1 {
                total_amount - total_distributed // last atom absorbs remainder
            } else {
                atom_share
            };

            let splits = self.atom_ledger.proportional_split(atom_id, share);
            total_distributed += splits.iter().map(|(_, s)| s).sum::<u64>();
            result.extend(splits);
        }

        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature_equity::FeatureEquityLedger;
    use crate::feature_set::build_set;
    use urace_settlement::payment_proof::PaymentProof;
    use urace_types::{WorkBid, WorkTask};
    use urace_work::work_market::WorkMarket;
    use urace_work::work_policy::WorkPolicy;

    fn open_market() -> Arc<WorkMarket> {
        Arc::new(WorkMarket::new(WorkPolicy {
            require_authority_check: false,
            governance_budget_threshold: i64::MAX,
            max_budget_ucr: i64::MAX,
            ..WorkPolicy::default()
        }))
    }

    fn seed_market_bids(market: &WorkMarket, capability: &str, prices: &[i64]) {
        for (i, &price) in prices.iter().enumerate() {
            let tid = format!("task-{capability}-{i}");
            market
                .post_task(
                    WorkTask {
                        task_id: tid.clone(),
                        required_capabilities: vec![capability.to_owned()],
                        budget_ucr: 1_000_000,
                        posted_at: "2026-01-01T00:00:00Z".to_owned(),
                        poster_peer_id: "poster".to_owned(),
                        economy_scope: urace_types::EconomyScope::default(),
                    },
                    false,
                )
                .unwrap();
            market
                .submit_bid(WorkBid {
                    bid_id: format!("bid-{capability}-{i}"),
                    executor_peer_id: format!("peer-{i}"),
                    task_id: tid,
                    bid_price_ucr: price,
                    capabilities: vec![capability.to_owned()],
                    submitted_at: "2026-01-01T00:01:00Z".to_owned(),
                    economy_scope: urace_types::EconomyScope::default(),
                })
                .unwrap();
        }
    }

    #[test]
    fn set_borrow_price_equals_sum_of_parts() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));

        sel.set_declared_price("atom-x", 400);
        sel.set_declared_price("atom-y", 600);

        let set = build_set(vec!["atom-x".to_owned(), "atom-y".to_owned()], "test-set");
        assert_eq!(sel.set_borrow_price(&set), 1_000);
    }

    #[test]
    fn anti_manipulation_floor_applied() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        // Market clearing price: median of [1000, 1000, 1000] = 1000 UCR.
        seed_market_bids(&market, "cap-floor", &[1000, 1000, 1000]);

        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.register_atom_capability("atom-manip", "cap-floor");
        // Declared = 50 = 5% of 1000 → below 10% threshold → floored to 900.
        sel.set_declared_price("atom-manip", 50);

        let price = sel.atom_borrow_price("atom-manip");
        assert_eq!(
            price, 900,
            "declared at 5% of market must be floored to 90%"
        );
    }

    #[test]
    fn no_manipulation_above_threshold() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        seed_market_bids(&market, "cap-ok", &[1000, 1000, 1000]);

        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.register_atom_capability("atom-ok", "cap-ok");
        // Declared = 500 = 50% of 1000 → above 10% anti-manipulation threshold (100) → floor
        // is NOT applied. PR-C ceiling = 10% of executor median (1000) = 100 → price clamped to
        // ceiling. The floor mechanism is inactive; the result reflects only the PR-C ceiling.
        sel.set_declared_price("atom-ok", 500);

        assert_eq!(sel.atom_borrow_price("atom-ok"), 100);
    }

    #[test]
    fn set_borrow_flow_full_success() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));

        sel.set_declared_price("atom-bs-1", 300);
        sel.set_declared_price("atom-bs-2", 300);
        let set = build_set(
            vec!["atom-bs-1".to_owned(), "atom-bs-2".to_owned()],
            "borrow-test",
        );

        let proof = PaymentProof::Solo {
            nonce: "test-solo".into(),
        };
        let keys = sel.borrow_set(&set, "borrower-a", &proof, 1).unwrap();
        assert_eq!(keys.len(), 2, "must return one key per atom");
        assert_eq!(keys[0].atom_id, "atom-bs-1");
        assert_eq!(keys[1].atom_id, "atom-bs-2");

        // Both atoms now have equity for borrower-a.
        assert_eq!(ledger.balance("atom-bs-1", "borrower-a"), 100);
        assert_eq!(ledger.balance("atom-bs-2", "borrower-a"), 100);
    }

    #[test]
    fn set_borrow_flow_rollback_on_partial_failure() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));

        // Pre-load atom-bs-fail to full capacity (10_000 bp) for the borrower.
        // acquire() rejects any further units beyond EQUITY_TOTAL_BP.
        ledger
            .acquire("atom-bs-fail", "borrower-b", 10_000)
            .unwrap();

        let set = build_set(
            vec!["atom-bs-ok".to_owned(), "atom-bs-fail".to_owned()],
            "partial-fail-test",
        );

        let proof = PaymentProof::Solo {
            nonce: "rollback-solo".into(),
        };
        let err = sel.borrow_set(&set, "borrower-b", &proof, 1).unwrap_err();
        assert!(
            matches!(err, SetBorrowError::AtomBorrowFailed { ref atom_id, .. } if atom_id == "atom-bs-fail"),
            "expected AtomBorrowFailed for atom-bs-fail, got {err:?}"
        );

        // atom-bs-ok must have been rolled back — balance unchanged.
        assert_eq!(
            ledger.balance("atom-bs-ok", "borrower-b"),
            0,
            "rolled-back atom must have zero balance"
        );
    }

    // ── PR-C ceiling tests ────────────────────────────────────────────────────

    #[test]
    fn ceiling_clamps_price_to_10pct_of_executor_median() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        // Seed 3 executor bids at 1000 UCR each → median = 1000.
        // 10% ceiling = 100 UCR.
        seed_market_bids(&market, "cap-ceil", &[1000, 1000, 1000]);

        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.register_atom_capability("atom-ceil", "cap-ceil");
        // Declared = 500 → above 10% anti-manipulation threshold (100) so no floor, but
        // ceiling = 10% of 1000 = 100 → price must be clamped to 100.
        sel.set_declared_price("atom-ceil", 500);

        let price = sel.atom_borrow_price("atom-ceil");
        assert_eq!(
            price, 100,
            "price must be clamped to 10% of executor median (PR-C)"
        );
    }

    #[test]
    fn ceiling_does_not_clamp_price_already_below_ceiling() {
        // When no market data exists the ceiling is absent, so a declared price below any
        // hypothetical ceiling passes through unchanged.
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        // No bids seeded → both market_clearing_price and median_executor_cost return None.

        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.register_atom_capability("atom-below", "cap-below");
        sel.set_declared_price("atom-below", 80);
        // No market data → ceiling absent, floor not triggered → declared passes through.
        let price = sel.atom_borrow_price("atom-below");
        assert_eq!(
            price, 80,
            "price {price} must pass through unchanged when no market data"
        );
    }

    #[test]
    fn check_price_ceiling_rejects_above_ceiling() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        seed_market_bids(&market, "cap-check", &[2000, 2000, 2000]);

        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.register_atom_capability("atom-check", "cap-check");
        // Ceiling = 10% of 2000 = 200. Any price > 200 must be rejected.
        let result = sel.check_price_ceiling("atom-check", 500);
        assert!(
            matches!(
                result,
                Err(SetBorrowError::CeilingExceeded {
                    price: 500,
                    ceiling: 200,
                    ..
                })
            ),
            "expected CeilingExceeded, got {result:?}"
        );
    }

    #[test]
    fn check_price_ceiling_accepts_at_or_below_ceiling() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        seed_market_bids(&market, "cap-ok2", &[2000, 2000, 2000]);

        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.register_atom_capability("atom-ok2", "cap-ok2");
        // Ceiling = 200. Price = 200 must be accepted.
        assert!(sel.check_price_ceiling("atom-ok2", 200).is_ok());
        // Price = 1 must be accepted.
        assert!(sel.check_price_ceiling("atom-ok2", 1).is_ok());
    }

    #[test]
    fn ceiling_passthrough_when_no_market_data() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        // No bids seeded → no market data.
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.register_atom_capability("atom-nmd", "cap-nmd");
        sel.set_declared_price("atom-nmd", 9999);
        // No market data → ceiling not applied; price passes through.
        let price = sel.atom_borrow_price("atom-nmd");
        assert_eq!(
            price, 9999,
            "no market data → price passes through unclamped"
        );
    }

    #[test]
    fn proportional_split_distributes_evenly() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        // atom-a: alice 60%, bob 40%
        ledger.acquire("atom-a", "alice", 6_000).unwrap();
        ledger.acquire("atom-a", "bob", 4_000).unwrap();
        // atom-b: carol 100%
        ledger.acquire("atom-b", "carol", 10_000).unwrap();

        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.set_declared_price("atom-a", 500);
        sel.set_declared_price("atom-b", 500);

        let set = build_set(vec!["atom-a".to_owned(), "atom-b".to_owned()], "split-test");
        // Total = 1000; each atom gets 500.
        // atom-a: alice=300 (60%), bob=200 (40%)
        // atom-b: carol=500 (100%)
        let splits = sel.proportional_split_for_set(&set, 1_000);
        let alice: u64 = splits
            .iter()
            .filter(|(h, _)| h == "alice")
            .map(|(_, s)| s)
            .sum();
        let bob: u64 = splits
            .iter()
            .filter(|(h, _)| h == "bob")
            .map(|(_, s)| s)
            .sum();
        let carol: u64 = splits
            .iter()
            .filter(|(h, _)| h == "carol")
            .map(|(_, s)| s)
            .sum();

        assert_eq!(alice, 300);
        assert_eq!(bob, 200);
        assert_eq!(carol, 500);
        assert_eq!(alice + bob + carol, 1_000);
    }

    // ── PR-D deprecation gate tests ───────────────────────────────────────────

    #[test]
    fn borrow_set_rejects_deprecated_atom() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));

        sel.mark_deprecated("atom-dep-x");
        let set = build_set(vec!["atom-dep-x".to_owned()], "depr-test");

        let proof = PaymentProof::Solo {
            nonce: "dep-solo".into(),
        };
        let err = sel.borrow_set(&set, "borrower-z", &proof, 1).unwrap_err();
        assert!(
            matches!(err, SetBorrowError::DeprecatedFeature { ref atom_id } if atom_id == "atom-dep-x"),
            "expected DeprecatedFeature, got {err:?}"
        );
    }

    #[test]
    fn borrow_set_allows_non_deprecated_atom() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));

        // Atom NOT marked deprecated — borrow must succeed.
        let set = build_set(vec!["atom-ok-x".to_owned()], "ok-test");
        let proof = PaymentProof::Solo {
            nonce: "ok-solo".into(),
        };
        let result = sel.borrow_set(&set, "borrower-ok", &proof, 1);
        assert!(
            result.is_ok(),
            "borrow of non-deprecated atom must succeed: {result:?}"
        );
    }

    // ── PR-A payment proof tests ──────────────────────────────────────────────

    #[test]
    fn borrow_set_solo_proof_bypasses_payment_check() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.set_declared_price("atom-pa-1", 500);
        let set = build_set(vec!["atom-pa-1".to_owned()], "pa-solo");
        let proof = PaymentProof::Solo { nonce: "s1".into() };
        let result = sel.borrow_set(&set, "borrower-pa", &proof, 10);
        assert!(
            result.is_ok(),
            "Solo proof must bypass payment check: {result:?}"
        );
    }

    #[test]
    fn borrow_set_lightning_proof_sufficient_payment_succeeds() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.set_declared_price("atom-ln-1", 100);
        let set = build_set(vec!["atom-ln-1".to_owned()], "pa-ln");
        // 100 UCR × 2 peg_rate = 200 sats required; pay exactly 200.
        let proof = PaymentProof::Lightning {
            invoice_id: "inv-1".into(),
            amount_sats: 200,
            settled_at: 1_000_000,
        };
        let result = sel.borrow_set(&set, "borrower-ln", &proof, 2);
        assert!(
            result.is_ok(),
            "sufficient Lightning payment must succeed: {result:?}"
        );
    }

    #[test]
    fn borrow_set_lightning_proof_insufficient_payment_rejected() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.set_declared_price("atom-ln-2", 1000);
        let set = build_set(vec!["atom-ln-2".to_owned()], "pa-ln-fail");
        // 1000 UCR × 2 peg_rate = 2000 sats required; pay only 1.
        let proof = PaymentProof::Lightning {
            invoice_id: "inv-fail".into(),
            amount_sats: 1,
            settled_at: 1_000_000,
        };
        let err = sel
            .borrow_set(&set, "borrower-ln-fail", &proof, 2)
            .unwrap_err();
        assert!(
            matches!(err, SetBorrowError::PaymentNotVerified { .. }),
            "insufficient payment must be rejected: {err:?}"
        );
    }

    // ── FairQuote coupling tests (Parity #1 wiring) ─────────────────────────

    #[test]
    fn atom_fair_quote_base_price_equals_atom_borrow_price() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.set_declared_price("atom-fq-base", 1_234);

        let q = sel.atom_fair_quote("atom-fq-base", &FairQuoteContext::default());
        assert_eq!(q.base_price_ucr, 1_234);
        assert!(!q.anti_manip_floor_applied);
        assert!(!q.executor_median_ceiling_applied);
        assert!(matches!(q.deprecation_state, DeprecationState::Active));
        q.validate().unwrap();
    }

    #[test]
    fn atom_fair_quote_marks_floor_fired() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        seed_market_bids(&market, "cap-fq-floor", &[1000, 1000, 1000]);
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.register_atom_capability("atom-fq-floor", "cap-fq-floor");
        sel.set_declared_price("atom-fq-floor", 50);

        let q = sel.atom_fair_quote("atom-fq-floor", &FairQuoteContext::default());
        assert!(q.anti_manip_floor_applied, "floor must fire");
        assert_eq!(q.base_price_ucr, 900);
    }

    #[test]
    fn atom_fair_quote_marks_ceiling_fired() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        seed_market_bids(&market, "cap-fq-ceil", &[1000, 1000, 1000]);
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.register_atom_capability("atom-fq-ceil", "cap-fq-ceil");
        sel.set_declared_price("atom-fq-ceil", 500);

        let q = sel.atom_fair_quote("atom-fq-ceil", &FairQuoteContext::default());
        assert!(q.executor_median_ceiling_applied, "ceiling must fire");
        assert_eq!(q.base_price_ucr, 100);
    }

    #[test]
    fn atom_fair_quote_force_deprecates() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.set_declared_price("atom-fq-dep", 500);
        sel.mark_deprecated("atom-fq-dep");

        let q = sel.atom_fair_quote("atom-fq-dep", &FairQuoteContext::default());
        assert!(matches!(q.deprecation_state, DeprecationState::Force));
        assert!(matches!(
            q.validate(),
            Err(crate::fair_quote::FairQuoteError::DeprecatedFeature)
        ));
    }

    #[test]
    fn set_fair_quote_preserves_atom_order() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.set_declared_price("atom-fq-a", 100);
        sel.set_declared_price("atom-fq-b", 200);

        let set = build_set(
            vec!["atom-fq-a".to_owned(), "atom-fq-b".to_owned()],
            "fq-set",
        );
        let quotes = sel.set_fair_quote(&set, &FairQuoteContext::default());
        assert_eq!(quotes.len(), 2);
        assert_eq!(quotes[0].base_price_ucr, 100);
        assert_eq!(quotes[1].base_price_ucr, 200);
    }

    #[test]
    fn borrow_set_systemic_release_bypasses_payment_check() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.set_declared_price("atom-sys-1", 999);
        let set = build_set(vec!["atom-sys-1".to_owned()], "pa-sys");
        let proof = PaymentProof::SystemicRelease { nonce: "n1".into() };
        let result = sel.borrow_set(&set, "borrower-sys", &proof, 100);
        assert!(
            result.is_ok(),
            "SystemicRelease proof must bypass payment check: {result:?}"
        );
    }
}
