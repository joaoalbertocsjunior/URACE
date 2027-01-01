//! Phase 0d.15 — Rollback intent routing.
//!
//! When a dispatched plan partially succeeds, the failed intent and its
//! committed predecessors must be unwound. This module builds a
//! [`RollbackPlan`] from a snapshot of committed intents:
//!
//! * Reversible writes (`WriteReversible`) map to a paired rollback verb via
//!   the static [`ROLLBACK_MAP`] (e.g. `GovernanceEscrowLock` →
//!   `GovernanceEscrowUnlock`).
//! * Reads do not roll back — they emit no rollback intents.
//! * Irreversible writes (`WriteIrreversible`) are fail-closed: the caller
//!   cannot unmint a token, cannot un-settle an EVM transfer. The pipeline
//!   returns [`RollbackError::NoRollbackForIrreversible`] and the operator
//!   routes a compensation proposal through governance.
//!
//! Rollback intents re-enter the same `intake → authority → executor`
//! pipeline — they are plain [`GoalSpec`]s that validate, authorize, and
//! audit via the normal gates.

use crate::goal_spec::GoalSpec;
use crate::verb_catalog::{spec as v1_spec, VerbClass, VerbId};
use std::collections::BTreeMap;

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum RollbackError {
    #[error("verb {verb:?} is irreversible — route compensation via governance")]
    NoRollbackForIrreversible { verb: VerbId },
    #[error("no rollback mapping registered for verb {verb:?}")]
    NoRollbackMapping { verb: VerbId },
    #[error("rollback inverse spec missing in v1 catalog for {verb:?}")]
    InverseNotInCatalog { verb: VerbId },
    #[error("extension verb {verb:?} has no rollback — register one via governance")]
    ExtensionWithoutRollback { verb: VerbId },
}

/// One rollback entry: a cloned GoalSpec with the inverse verb and the original's args.
#[derive(Debug, Clone, PartialEq)]
pub struct RollbackPlan {
    pub rollback_intents: Vec<GoalSpec>,
}

impl RollbackPlan {
    pub fn is_empty(&self) -> bool {
        self.rollback_intents.is_empty()
    }

    pub fn len(&self) -> usize {
        self.rollback_intents.len()
    }
}

/// Static rollback map for v1 catalog verbs. Only reversible writes map here;
/// additions are governance-gated (same gate as extension registration).
fn rollback_verb_for(verb: VerbId) -> Option<VerbId> {
    match verb {
        VerbId::LedgerTokenTransfer => Some(VerbId::LedgerTokenTransfer),
        VerbId::GovernanceEscrowLock => Some(VerbId::GovernanceEscrowUnlock),
        VerbId::GovernanceMetaEscrowLock => Some(VerbId::GovernanceMetaEscrowUnlock),
        VerbId::ExchangeFeatureEquityOpenBorrow => Some(VerbId::ExchangeFeatureEquityCloseBorrow),
        VerbId::WorkCommitBid => Some(VerbId::WorkRevealBid),
        _ => None,
    }
}

/// Build a rollback plan for a list of already-committed intents, in reverse
/// commit order (last-committed-first-rolled-back).
pub fn build_rollback_plan(committed: &[GoalSpec]) -> Result<RollbackPlan, RollbackError> {
    let mut out = Vec::new();
    for g in committed.iter().rev() {
        let spec = match v1_spec(g.verb) {
            Some(s) => s,
            None => {
                return Err(RollbackError::ExtensionWithoutRollback { verb: g.verb });
            }
        };
        match spec.class {
            VerbClass::Read => continue,
            VerbClass::WriteIrreversible => {
                return Err(RollbackError::NoRollbackForIrreversible { verb: g.verb });
            }
            VerbClass::WriteReversible => {}
        }
        let inverse =
            rollback_verb_for(g.verb).ok_or(RollbackError::NoRollbackMapping { verb: g.verb })?;
        if v1_spec(inverse).is_none() {
            return Err(RollbackError::InverseNotInCatalog { verb: inverse });
        }
        out.push(rollback_goal(g, inverse));
    }
    Ok(RollbackPlan {
        rollback_intents: out,
    })
}

fn rollback_goal(src: &GoalSpec, inverse: VerbId) -> GoalSpec {
    let mut args = src.args.clone();
    args.insert(
        "rollback_of_nonce".into(),
        serde_json::Value::String(src.nonce.clone()),
    );
    args.insert(
        "rollback_of_epoch".into(),
        serde_json::Value::Number(src.epoch.into()),
    );
    GoalSpec {
        goal_spec_version: src.goal_spec_version,
        catalog_hash: src.catalog_hash.clone(),
        verb: inverse,
        scope: src.scope.clone(),
        title: format!("ROLLBACK: {}", src.title),
        reason: Some(format!("rollback of nonce={}", src.nonce)),
        args,
        confirm_token: src.confirm_token.clone(),
        nonce: synthesize_rollback_nonce(&src.nonce),
        epoch: src.epoch,
    }
}

fn synthesize_rollback_nonce(src: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"rollback:");
    h.update(src.as_bytes());
    hex::encode(&h.finalize()[..16])
}

/// Report what *would* roll back without building the plan — useful for the
/// human disambiguation path (0d.20) so the operator sees scope first.
pub fn preview_rollback(committed: &[GoalSpec]) -> BTreeMap<VerbId, usize> {
    let mut counts: BTreeMap<VerbId, usize> = BTreeMap::new();
    for g in committed {
        let spec = match v1_spec(g.verb) {
            Some(s) => s,
            None => continue,
        };
        if matches!(spec.class, VerbClass::WriteReversible) && rollback_verb_for(g.verb).is_some() {
            *counts.entry(g.verb).or_insert(0) += 1;
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::catalog_v1_hash;

    fn goal(verb: VerbId, nonce_byte: u8) -> GoalSpec {
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: "implementation".into(),
            title: "t".into(),
            reason: None,
            args: BTreeMap::new(),
            confirm_token: Some("tok".into()),
            nonce: hex::encode([nonce_byte; 16]),
            epoch: 7,
        }
    }

    #[test]
    fn reads_produce_no_rollback() {
        let plan = build_rollback_plan(&[goal(VerbId::AuthorityResolve, 1)]).expect("ok");
        assert!(plan.is_empty());
    }

    #[test]
    fn irreversible_rejected() {
        let err = build_rollback_plan(&[goal(VerbId::LedgerTokenMint, 1)]).unwrap_err();
        assert_eq!(
            err,
            RollbackError::NoRollbackForIrreversible {
                verb: VerbId::LedgerTokenMint,
            }
        );
    }

    #[test]
    fn escrow_lock_rolls_back_to_unlock() {
        let plan = build_rollback_plan(&[goal(VerbId::GovernanceEscrowLock, 1)]).expect("ok");
        assert_eq!(plan.len(), 1);
        assert_eq!(
            plan.rollback_intents[0].verb,
            VerbId::GovernanceEscrowUnlock
        );
        assert_eq!(plan.rollback_intents[0].title, "ROLLBACK: t");
        assert_eq!(plan.rollback_intents[0].epoch, 7);
    }

    #[test]
    fn rollback_order_is_reverse_commit_order() {
        let a = goal(VerbId::GovernanceEscrowLock, 1);
        let b = goal(VerbId::GovernanceMetaEscrowLock, 2);
        let plan = build_rollback_plan(&[a.clone(), b.clone()]).expect("ok");
        assert_eq!(plan.len(), 2);
        // b committed last → rolled back first.
        assert_eq!(
            plan.rollback_intents[0].verb,
            VerbId::GovernanceMetaEscrowUnlock
        );
        assert_eq!(
            plan.rollback_intents[1].verb,
            VerbId::GovernanceEscrowUnlock
        );
    }

    #[test]
    fn rollback_nonce_is_deterministic_and_unique() {
        let a = goal(VerbId::GovernanceEscrowLock, 1);
        let plan1 = build_rollback_plan(std::slice::from_ref(&a)).expect("ok");
        let plan2 = build_rollback_plan(std::slice::from_ref(&a)).expect("ok");
        assert_eq!(
            plan1.rollback_intents[0].nonce,
            plan2.rollback_intents[0].nonce
        );
        assert_ne!(plan1.rollback_intents[0].nonce, a.nonce);
    }

    #[test]
    fn rollback_args_carry_original_identifiers() {
        let plan = build_rollback_plan(&[goal(VerbId::GovernanceEscrowLock, 1)]).expect("ok");
        let args = &plan.rollback_intents[0].args;
        assert_eq!(
            args.get("rollback_of_epoch").and_then(|v| v.as_u64()),
            Some(7)
        );
        assert!(args.contains_key("rollback_of_nonce"));
    }

    #[test]
    fn extension_without_mapping_fails_closed() {
        let mut g = goal(VerbId::Extension(42), 1);
        g.catalog_hash = hex::encode(catalog_v1_hash());
        let err = build_rollback_plan(&[g]).unwrap_err();
        assert!(matches!(
            err,
            RollbackError::ExtensionWithoutRollback { .. }
        ));
    }

    #[test]
    fn preview_counts_rollback_candidates() {
        let plan = [
            goal(VerbId::AuthorityResolve, 1),
            goal(VerbId::GovernanceEscrowLock, 2),
            goal(VerbId::GovernanceEscrowLock, 3),
        ];
        let counts = preview_rollback(&plan);
        assert_eq!(counts.get(&VerbId::GovernanceEscrowLock).copied(), Some(2));
        assert_eq!(counts.get(&VerbId::AuthorityResolve).copied(), None);
    }
}
