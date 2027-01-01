//! Phase 0d.14 — Dry-plan gate: compose per-intent dry-runs into one verdict.
//!
//! Single-intent dry-runs (0d.5) are necessary but not sufficient — a plan
//! that contains N intents must dry-run every one before any one of them
//! dispatches. If any single intent's dry-run fails, the whole plan is
//! rejected; the executor never sees a partially-validated plan.
//!
//! The aggregated [`DryPlanReport`] carries the per-intent reports plus roll-up
//! counters (total estimated cost in micro-UCR, per-class write/read counts,
//! the union of predicted side effects). Callers use the aggregate to decide
//! whether to lock collateral, surface the plan to a human, or dispatch.

use crate::goal_spec::GoalSpec;
use crate::quality::{DryRunError, DryRunGate, DryRunReport};
use crate::verb_catalog::{spec as v1_spec, VerbClass};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DryPlanReport {
    pub per_intent: Vec<DryRunReport>,
    pub total_estimated_micro_ucr: u64,
    pub irreversible_writes: usize,
    pub reversible_writes: usize,
    pub reads: usize,
    pub predicted_side_effects_union: Vec<String>,
}

impl PartialEq for DryRunReport {
    fn eq(&self, other: &Self) -> bool {
        self.would_succeed == other.would_succeed
            && self.estimated_cost_micro_ucr == other.estimated_cost_micro_ucr
            && self.predicted_side_effects == other.predicted_side_effects
    }
}

impl Eq for DryRunReport {}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum DryPlanError {
    #[error("plan is empty — dry-plan refuses to admit a no-op dispatch")]
    EmptyPlan,
    #[error("intent {intent_index} dry-run failed: {source}")]
    IntentDryRunFailed {
        intent_index: usize,
        source: DryRunError,
    },
    #[error("intent {intent_index} dry-run returned would_succeed=false")]
    IntentWouldFail { intent_index: usize },
}

/// Compose a DryRunGate into a plan-level gate. The gate is called once per
/// intent in input order. The first failure short-circuits (fail-fast).
pub struct DryPlanGate<G: DryRunGate> {
    gate: G,
}

impl<G: DryRunGate> DryPlanGate<G> {
    pub fn new(gate: G) -> Self {
        Self { gate }
    }

    pub fn inner(&self) -> &G {
        &self.gate
    }

    pub fn dry_plan(&self, intents: &[GoalSpec]) -> Result<DryPlanReport, DryPlanError> {
        if intents.is_empty() {
            return Err(DryPlanError::EmptyPlan);
        }
        let mut per_intent = Vec::with_capacity(intents.len());
        let mut total: u64 = 0;
        let mut irreversible = 0usize;
        let mut reversible = 0usize;
        let mut reads = 0usize;
        let mut effects_union: Vec<String> = Vec::new();
        for (idx, g) in intents.iter().enumerate() {
            let r = self
                .gate
                .dry_run(g)
                .map_err(|source| DryPlanError::IntentDryRunFailed {
                    intent_index: idx,
                    source,
                })?;
            if !r.would_succeed {
                return Err(DryPlanError::IntentWouldFail { intent_index: idx });
            }
            total = total.saturating_add(r.estimated_cost_micro_ucr);
            if let Some(s) = v1_spec(g.verb) {
                match s.class {
                    VerbClass::Read => reads += 1,
                    VerbClass::WriteReversible => reversible += 1,
                    VerbClass::WriteIrreversible => irreversible += 1,
                }
            }
            for e in &r.predicted_side_effects {
                if !effects_union.contains(e) {
                    effects_union.push(e.clone());
                }
            }
            per_intent.push(r);
        }
        effects_union.sort();
        Ok(DryPlanReport {
            per_intent,
            total_estimated_micro_ucr: total,
            irreversible_writes: irreversible,
            reversible_writes: reversible,
            reads,
            predicted_side_effects_union: effects_union,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::quality::DeterministicDryRunGate;
    use crate::verb_catalog::{catalog_v1_hash, VerbId};
    use std::collections::BTreeMap;

    fn goal(verb: VerbId) -> GoalSpec {
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: "implementation".into(),
            title: "t".into(),
            reason: None,
            args: BTreeMap::new(),
            confirm_token: Some("tok".into()),
            nonce: hex::encode([1u8; 16]),
            epoch: 0,
        }
    }

    #[test]
    fn empty_plan_rejected() {
        let gate = DryPlanGate::new(DeterministicDryRunGate);
        let err = gate.dry_plan(&[]).unwrap_err();
        assert_eq!(err, DryPlanError::EmptyPlan);
    }

    #[test]
    fn single_read_plan_admitted() {
        let gate = DryPlanGate::new(DeterministicDryRunGate);
        let r = gate
            .dry_plan(&[goal(VerbId::AuthorityResolve)])
            .expect("ok");
        assert_eq!(r.per_intent.len(), 1);
        assert_eq!(r.reads, 1);
        assert_eq!(r.reversible_writes, 0);
        assert_eq!(r.irreversible_writes, 0);
    }

    #[test]
    fn mixed_plan_aggregates_counts() {
        let gate = DryPlanGate::new(DeterministicDryRunGate);
        let r = gate
            .dry_plan(&[
                goal(VerbId::AuthorityResolve),
                goal(VerbId::LedgerTokenMint),
                goal(VerbId::LedgerTokenBurn),
            ])
            .expect("ok");
        assert_eq!(r.per_intent.len(), 3);
        assert_eq!(r.reads, 1);
        assert_eq!(r.irreversible_writes, 2);
    }

    #[test]
    fn total_cost_sums_across_intents() {
        let gate = DryPlanGate::new(DeterministicDryRunGate);
        let one = gate
            .dry_plan(&[goal(VerbId::LedgerTokenMint)])
            .expect("ok")
            .total_estimated_micro_ucr;
        let two = gate
            .dry_plan(&[goal(VerbId::LedgerTokenMint), goal(VerbId::LedgerTokenMint)])
            .expect("ok")
            .total_estimated_micro_ucr;
        assert_eq!(two, one.saturating_add(one));
    }

    #[test]
    fn side_effects_union_is_deduplicated_and_sorted() {
        let gate = DryPlanGate::new(DeterministicDryRunGate);
        let r = gate
            .dry_plan(&[goal(VerbId::LedgerTokenMint), goal(VerbId::LedgerTokenMint)])
            .expect("ok");
        let mut sorted = r.predicted_side_effects_union.clone();
        sorted.sort();
        assert_eq!(r.predicted_side_effects_union, sorted);
        // Set-ness: no exact duplicates.
        let mut dedup = sorted.clone();
        dedup.dedup();
        assert_eq!(dedup.len(), sorted.len());
    }
}
