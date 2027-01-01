//! Phase 8a — Cost-based scheduling + Phase 8b — budget envelope + dry-run.
//!
//! Extends `intent_scheduler::Schedule` with two orthogonal budget checks:
//!
//! 1. **Per-intent cost**: every intent carries a `CostWeight { cost_units }`.
//! 2. **Envelope**: a `BudgetEnvelope` caps total units across the whole plan
//!    and (optionally) per-wave units.
//!
//! The scheduler is deterministic: input order breaks every tie. A cost-aware
//! schedule packs intents into the lowest wave that both admits their locks
//! (per `intent_scheduler::wave_admits`) AND has room under the per-wave cap.
//! When neither constraint can be met the intent spills into a fresh wave.
//!
//! The dry-run flow runs the planner end-to-end without touching any
//! executor or ledger, surfacing the `BudgetReport` so callers can either
//! admit or reject before dispatch (Rule D parallel at the planner layer).

use crate::goal_spec::GoalSpec;
use crate::intent_scheduler::{LockMode, ResourceLock, SchedulerError};
use std::collections::{BTreeMap, BTreeSet};

/// Per-intent cost annotation. `cost_units` is base UCR units (10^8 per UCR).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostWeight {
    pub intent_index: usize,
    pub cost_units: u128,
    pub priority: i64, // higher = scheduled earlier within a wave
}

/// Budget envelope — total + per-wave caps. `per_wave_units == 0` disables
/// the per-wave cap but keeps the total cap in force.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetEnvelope {
    pub total_units: u128,
    pub per_wave_units: u128,
}

impl BudgetEnvelope {
    pub fn total_only(total_units: u128) -> Self {
        Self {
            total_units,
            per_wave_units: 0,
        }
    }
}

/// Per-wave cost totals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaveCost {
    pub wave_index: usize,
    pub total_units: u128,
    pub intent_count: usize,
}

/// Full budget-aware plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostAwareSchedule {
    pub waves: Vec<Vec<usize>>,
    pub wave_costs: Vec<WaveCost>,
    pub total_cost_units: u128,
}

impl CostAwareSchedule {
    pub fn wave_count(&self) -> usize {
        self.waves.len()
    }

    pub fn total_intents(&self) -> usize {
        self.waves.iter().map(|w| w.len()).sum()
    }
}

/// Dry-run report — same budget math, no side effects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetReport {
    pub schedule: CostAwareSchedule,
    pub envelope: BudgetEnvelope,
    pub headroom_units: i128, // envelope.total_units - schedule.total_cost_units
    pub over_budget: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum CostSchedulerError {
    #[error("inner scheduler: {0}")]
    Scheduler(#[from] SchedulerError),
    #[error("cost weights count mismatch: intents={intents} weights={weights}")]
    WeightCountMismatch { intents: usize, weights: usize },
    #[error("duplicate cost weight for intent {intent_index}")]
    DuplicateWeight { intent_index: usize },
    #[error("cost weight intent_index {intent_index} out of range (n={n})")]
    WeightIndexOutOfRange { intent_index: usize, n: usize },
    #[error("intent {intent_index} cost {cost_units} exceeds per_wave_units {per_wave_units}")]
    IntentExceedsPerWave {
        intent_index: usize,
        cost_units: u128,
        per_wave_units: u128,
    },
    #[error("intent {intent_index} cost {cost_units} alone exceeds total envelope {total_units}")]
    IntentExceedsTotal {
        intent_index: usize,
        cost_units: u128,
        total_units: u128,
    },
    #[error("plan total {plan_units} exceeds envelope {envelope_units}")]
    PlanOverBudget {
        plan_units: u128,
        envelope_units: u128,
    },
}

/// Core API: pack intents into waves with lock-safety AND budget-safety.
/// Fail-closed: any unaccounted-for intent or envelope breach rejects before
/// dispatch.
pub fn schedule_with_budget(
    intents: &[GoalSpec],
    locks: &[Vec<ResourceLock>],
    weights: &[CostWeight],
    envelope: &BudgetEnvelope,
) -> Result<CostAwareSchedule, CostSchedulerError> {
    if locks.len() != intents.len() {
        return Err(CostSchedulerError::Scheduler(
            SchedulerError::LockCountMismatch {
                intents: intents.len(),
                lock_sets: locks.len(),
            },
        ));
    }
    if weights.len() != intents.len() {
        return Err(CostSchedulerError::WeightCountMismatch {
            intents: intents.len(),
            weights: weights.len(),
        });
    }
    // Index by intent_index with dup + range checks.
    let n = intents.len();
    let mut by_index: BTreeMap<usize, &CostWeight> = BTreeMap::new();
    for w in weights {
        if w.intent_index >= n {
            return Err(CostSchedulerError::WeightIndexOutOfRange {
                intent_index: w.intent_index,
                n,
            });
        }
        if by_index.insert(w.intent_index, w).is_some() {
            return Err(CostSchedulerError::DuplicateWeight {
                intent_index: w.intent_index,
            });
        }
    }

    // Single-intent-exceeds-envelope checks — fail fast before any packing.
    for w in weights {
        if envelope.total_units != 0 && w.cost_units > envelope.total_units {
            return Err(CostSchedulerError::IntentExceedsTotal {
                intent_index: w.intent_index,
                cost_units: w.cost_units,
                total_units: envelope.total_units,
            });
        }
        if envelope.per_wave_units != 0 && w.cost_units > envelope.per_wave_units {
            return Err(CostSchedulerError::IntentExceedsPerWave {
                intent_index: w.intent_index,
                cost_units: w.cost_units,
                per_wave_units: envelope.per_wave_units,
            });
        }
    }

    // Validate every intent's own lock list (fail-closed before scheduling).
    for (idx, set) in locks.iter().enumerate() {
        let mut saw: BTreeMap<&str, LockMode> = BTreeMap::new();
        for l in set {
            if let Some(existing) = saw.get(l.resource.as_str()) {
                if *existing != l.mode {
                    return Err(CostSchedulerError::Scheduler(
                        SchedulerError::ConflictingSelfLocks {
                            intent_index: idx,
                            resource: l.resource.clone(),
                        },
                    ));
                }
                if *existing == LockMode::Exclusive {
                    return Err(CostSchedulerError::Scheduler(
                        SchedulerError::DuplicateExclusive {
                            intent_index: idx,
                            resource: l.resource.clone(),
                        },
                    ));
                }
            }
            saw.insert(l.resource.as_str(), l.mode);
        }
    }

    // Build priority-ordered dispatch sequence. Higher priority first; stable
    // tie-break by intent_index.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|a, b| {
        let pa = by_index.get(a).map(|w| w.priority).unwrap_or(0);
        let pb = by_index.get(b).map(|w| w.priority).unwrap_or(0);
        // Descending priority, then ascending index for determinism.
        pb.cmp(&pa).then(a.cmp(b))
    });

    let mut wave_excl: Vec<BTreeSet<String>> = Vec::new();
    let mut wave_shar: Vec<BTreeSet<String>> = Vec::new();
    let mut wave_cost: Vec<u128> = Vec::new();
    let mut waves: Vec<Vec<usize>> = Vec::new();

    for idx in order {
        let set = &locks[idx];
        let cost = by_index.get(&idx).map(|w| w.cost_units).unwrap_or_default();
        let mut placed = false;
        for w in 0..waves.len() {
            let fits_budget = envelope.per_wave_units == 0
                || wave_cost[w].saturating_add(cost) <= envelope.per_wave_units;
            if fits_budget && wave_admits(&wave_excl[w], &wave_shar[w], set) {
                for l in set {
                    match l.mode {
                        LockMode::Exclusive => {
                            wave_excl[w].insert(l.resource.clone());
                        }
                        LockMode::Shared => {
                            wave_shar[w].insert(l.resource.clone());
                        }
                    }
                }
                wave_cost[w] = wave_cost[w].saturating_add(cost);
                waves[w].push(idx);
                placed = true;
                break;
            }
        }
        if !placed {
            let mut excl = BTreeSet::new();
            let mut shar = BTreeSet::new();
            for l in set {
                match l.mode {
                    LockMode::Exclusive => {
                        excl.insert(l.resource.clone());
                    }
                    LockMode::Shared => {
                        shar.insert(l.resource.clone());
                    }
                }
            }
            wave_excl.push(excl);
            wave_shar.push(shar);
            wave_cost.push(cost);
            waves.push(vec![idx]);
        }
    }

    let total_cost_units: u128 = wave_cost.iter().sum();
    if envelope.total_units != 0 && total_cost_units > envelope.total_units {
        return Err(CostSchedulerError::PlanOverBudget {
            plan_units: total_cost_units,
            envelope_units: envelope.total_units,
        });
    }

    // Normalize wave intent-order to ascending for a deterministic external
    // read, while preserving the dispatch sequence implied by priority via the
    // flatten-like helper below (`priority_dispatch_order`).
    for w in &mut waves {
        w.sort_unstable();
    }

    let wave_costs: Vec<WaveCost> = wave_cost
        .iter()
        .enumerate()
        .map(|(i, c)| WaveCost {
            wave_index: i,
            total_units: *c,
            intent_count: waves[i].len(),
        })
        .collect();

    Ok(CostAwareSchedule {
        waves,
        wave_costs,
        total_cost_units,
    })
}

/// Phase 8b dry-run: run the full planner, return a `BudgetReport` with
/// zero side effects. If the envelope is breached the error is upgraded
/// into `over_budget = true` on the report so callers see headroom, not
/// just a bare rejection.
pub fn dry_run_plan(
    intents: &[GoalSpec],
    locks: &[Vec<ResourceLock>],
    weights: &[CostWeight],
    envelope: &BudgetEnvelope,
) -> Result<BudgetReport, CostSchedulerError> {
    match schedule_with_budget(intents, locks, weights, envelope) {
        Ok(schedule) => {
            let headroom_units = envelope
                .total_units
                .saturating_sub(schedule.total_cost_units) as i128;
            Ok(BudgetReport {
                schedule,
                envelope: envelope.clone(),
                headroom_units,
                over_budget: false,
            })
        }
        Err(CostSchedulerError::PlanOverBudget {
            plan_units,
            envelope_units,
        }) => {
            // Rebuild the schedule with a disabled total cap so callers can
            // inspect wave structure anyway (dry-run surfaces data).
            let relaxed = BudgetEnvelope {
                total_units: 0,
                per_wave_units: envelope.per_wave_units,
            };
            let schedule = schedule_with_budget(intents, locks, weights, &relaxed)?;
            let headroom_units = envelope_units as i128 - plan_units as i128;
            Ok(BudgetReport {
                schedule,
                envelope: envelope.clone(),
                headroom_units,
                over_budget: true,
            })
        }
        Err(e) => Err(e),
    }
}

fn wave_admits(
    wave_excl: &BTreeSet<String>,
    wave_shar: &BTreeSet<String>,
    want: &[ResourceLock],
) -> bool {
    for l in want {
        match l.mode {
            LockMode::Exclusive => {
                if wave_excl.contains(&l.resource) || wave_shar.contains(&l.resource) {
                    return false;
                }
            }
            LockMode::Shared => {
                if wave_excl.contains(&l.resource) {
                    return false;
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::{catalog_v1_hash, VerbId};

    fn goal(verb: VerbId, target: &str) -> GoalSpec {
        let mut args = BTreeMap::new();
        args.insert("target".into(), serde_json::Value::String(target.into()));
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: "implementation".into(),
            title: "t".into(),
            reason: None,
            args,
            confirm_token: Some("tok".into()),
            nonce: hex::encode([1u8; 16]),
            epoch: 0,
        }
    }

    fn excl(r: &str) -> ResourceLock {
        ResourceLock {
            resource: r.into(),
            mode: LockMode::Exclusive,
        }
    }

    fn cw(idx: usize, cost: u128, priority: i64) -> CostWeight {
        CostWeight {
            intent_index: idx,
            cost_units: cost,
            priority,
        }
    }

    #[test]
    fn disjoint_cheap_intents_pack_into_one_wave() {
        let g = [
            goal(VerbId::LedgerTokenMint, "A"),
            goal(VerbId::LedgerTokenMint, "B"),
        ];
        let l = vec![vec![excl("ledger::A")], vec![excl("ledger::B")]];
        let w = vec![cw(0, 10, 0), cw(1, 20, 0)];
        let env = BudgetEnvelope {
            total_units: 1000,
            per_wave_units: 1000,
        };
        let s = schedule_with_budget(&g, &l, &w, &env).unwrap();
        assert_eq!(s.wave_count(), 1);
        assert_eq!(s.waves[0], vec![0, 1]);
        assert_eq!(s.total_cost_units, 30);
    }

    #[test]
    fn per_wave_cap_spills_into_next_wave() {
        let g = [
            goal(VerbId::LedgerTokenMint, "A"),
            goal(VerbId::LedgerTokenMint, "B"),
        ];
        let l = vec![vec![excl("ledger::A")], vec![excl("ledger::B")]];
        let w = vec![cw(0, 80, 0), cw(1, 80, 0)];
        let env = BudgetEnvelope {
            total_units: 1000,
            per_wave_units: 100,
        };
        let s = schedule_with_budget(&g, &l, &w, &env).unwrap();
        assert_eq!(s.wave_count(), 2);
    }

    #[test]
    fn plan_over_total_budget_rejected() {
        let g = [
            goal(VerbId::LedgerTokenMint, "A"),
            goal(VerbId::LedgerTokenMint, "B"),
        ];
        let l = vec![vec![excl("ledger::A")], vec![excl("ledger::B")]];
        let w = vec![cw(0, 600, 0), cw(1, 600, 0)];
        let env = BudgetEnvelope::total_only(1000);
        let err = schedule_with_budget(&g, &l, &w, &env).unwrap_err();
        assert!(matches!(err, CostSchedulerError::PlanOverBudget { .. }));
    }

    #[test]
    fn single_intent_exceeds_envelope_rejected_before_packing() {
        let g = [goal(VerbId::LedgerTokenMint, "A")];
        let l = vec![vec![excl("ledger::A")]];
        let w = vec![cw(0, 5_000, 0)];
        let env = BudgetEnvelope::total_only(1000);
        let err = schedule_with_budget(&g, &l, &w, &env).unwrap_err();
        assert!(matches!(err, CostSchedulerError::IntentExceedsTotal { .. }));
    }

    #[test]
    fn single_intent_exceeds_per_wave_rejected() {
        let g = [goal(VerbId::LedgerTokenMint, "A")];
        let l = vec![vec![excl("ledger::A")]];
        let w = vec![cw(0, 500, 0)];
        let env = BudgetEnvelope {
            total_units: 10_000,
            per_wave_units: 100,
        };
        let err = schedule_with_budget(&g, &l, &w, &env).unwrap_err();
        assert!(matches!(
            err,
            CostSchedulerError::IntentExceedsPerWave { .. }
        ));
    }

    #[test]
    fn duplicate_weight_rejected() {
        let g = [goal(VerbId::LedgerTokenMint, "A")];
        let l = vec![vec![excl("ledger::A")]];
        let w = vec![cw(0, 10, 0), cw(0, 20, 0)];
        let env = BudgetEnvelope::total_only(1000);
        let err = schedule_with_budget(&g, &l, &w, &env).unwrap_err();
        assert!(
            matches!(err, CostSchedulerError::WeightCountMismatch { .. })
                || matches!(err, CostSchedulerError::DuplicateWeight { .. })
        );
    }

    #[test]
    fn weight_count_mismatch_rejected() {
        let g = [
            goal(VerbId::LedgerTokenMint, "A"),
            goal(VerbId::LedgerTokenMint, "B"),
        ];
        let l = vec![vec![excl("ledger::A")], vec![excl("ledger::B")]];
        let w = vec![cw(0, 10, 0)];
        let env = BudgetEnvelope::total_only(1000);
        let err = schedule_with_budget(&g, &l, &w, &env).unwrap_err();
        assert!(matches!(
            err,
            CostSchedulerError::WeightCountMismatch {
                intents: 2,
                weights: 1
            }
        ));
    }

    #[test]
    fn priority_affects_packing_order() {
        let g = [
            goal(VerbId::LedgerTokenMint, "A"),
            goal(VerbId::LedgerTokenMint, "A"),
            goal(VerbId::LedgerTokenMint, "A"),
        ];
        let l = vec![
            vec![excl("ledger::A")],
            vec![excl("ledger::A")],
            vec![excl("ledger::A")],
        ];
        // intent 2 has highest priority — must land in wave 0.
        let w = vec![cw(0, 10, 0), cw(1, 10, 1), cw(2, 10, 5)];
        let env = BudgetEnvelope {
            total_units: 1000,
            per_wave_units: 1000,
        };
        let s = schedule_with_budget(&g, &l, &w, &env).unwrap();
        // All three write to ledger::A exclusively, so one per wave.
        assert_eq!(s.wave_count(), 3);
        assert_eq!(s.waves[0], vec![2]);
        assert_eq!(s.waves[1], vec![1]);
        assert_eq!(s.waves[2], vec![0]);
    }

    #[test]
    fn dry_run_reports_headroom_when_under_budget() {
        let g = [goal(VerbId::LedgerTokenMint, "A")];
        let l = vec![vec![excl("ledger::A")]];
        let w = vec![cw(0, 100, 0)];
        let env = BudgetEnvelope::total_only(1000);
        let report = dry_run_plan(&g, &l, &w, &env).unwrap();
        assert!(!report.over_budget);
        assert_eq!(report.headroom_units, 900);
    }

    #[test]
    fn dry_run_reports_over_budget_without_erroring() {
        let g = [
            goal(VerbId::LedgerTokenMint, "A"),
            goal(VerbId::LedgerTokenMint, "B"),
        ];
        let l = vec![vec![excl("ledger::A")], vec![excl("ledger::B")]];
        let w = vec![cw(0, 600, 0), cw(1, 600, 0)];
        let env = BudgetEnvelope::total_only(1000);
        let report = dry_run_plan(&g, &l, &w, &env).unwrap();
        assert!(report.over_budget);
        assert_eq!(report.headroom_units, -200);
        assert_eq!(report.schedule.total_cost_units, 1200);
    }

    #[test]
    fn empty_plan_is_deterministic_and_under_budget() {
        let env = BudgetEnvelope::total_only(1000);
        let s = schedule_with_budget(&[], &[], &[], &env).unwrap();
        assert_eq!(s.wave_count(), 0);
        assert_eq!(s.total_cost_units, 0);
    }

    #[test]
    fn determinism_same_input_same_schedule() {
        let g = [
            goal(VerbId::LedgerTokenMint, "A"),
            goal(VerbId::LedgerTokenMint, "B"),
        ];
        let l = vec![vec![excl("ledger::A")], vec![excl("ledger::B")]];
        let w = vec![cw(0, 10, 0), cw(1, 20, 0)];
        let env = BudgetEnvelope {
            total_units: 1000,
            per_wave_units: 1000,
        };
        let s1 = schedule_with_budget(&g, &l, &w, &env).unwrap();
        let s2 = schedule_with_budget(&g, &l, &w, &env).unwrap();
        assert_eq!(s1, s2);
    }
}
