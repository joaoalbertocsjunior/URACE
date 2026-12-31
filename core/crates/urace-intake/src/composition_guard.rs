//! Phase 0d.7 — Capability-closure reducer + CompositionGuard.
//!
//! When the splitter (0d.6) produces N intents, the pipeline dispatches them
//! as a composed plan. The composed authority is the *union* of every
//! fragment's required capabilities — composition authority must never exceed
//! the caller's delegated authority (same invariant as
//! `urace-exchange/src/composition.rs`, but applied pre-dispatch).
//!
//! Capability derivation:
//!   * Every verb implies at least one capability named after its owner crate
//!     (e.g. `urace-ledger::write` for a mint).
//!   * Every scope_gate contributes an additional capability
//!     (e.g. `D4`, `MintGate`).
//!   * Blocked-from-freeform verbs contribute a sentinel `__blocked__`
//!     capability so the guard rejects them even if the caller's delegation
//!     list is a superset — defense in depth.
//!
//! Fail-closed: `enforce` returns a typed [`CompositionError`] on any excess.

use crate::goal_spec::GoalSpec;
use crate::verb_catalog::{spec as v1_spec, VerbClass, VerbId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub type CapabilitySet = BTreeSet<String>;

/// Canonical capability names. Use these constants rather than ad-hoc strings
/// so typos break compilation.
pub const CAP_BLOCKED_SENTINEL: &str = "__blocked_from_freeform__";
pub const CAP_WRITE_IRREVERSIBLE: &str = "write.irreversible";
pub const CAP_WRITE_REVERSIBLE: &str = "write.reversible";
pub const CAP_READ: &str = "read";

/// Derive the capability closure over a list of intents.
pub fn capability_closure(intents: &[GoalSpec]) -> CapabilitySet {
    let mut out = BTreeSet::new();
    for g in intents {
        for cap in verb_capabilities(g.verb) {
            out.insert(cap);
        }
    }
    out
}

fn verb_capabilities(verb: VerbId) -> Vec<String> {
    let mut out = Vec::new();
    let s = match v1_spec(verb) {
        Some(s) => s,
        None => {
            out.push(format!("extension::{verb:?}"));
            return out;
        }
    };
    out.push(format!("{}::op", s.owner_crate));
    out.push(
        match s.class {
            VerbClass::Read => CAP_READ,
            VerbClass::WriteReversible => CAP_WRITE_REVERSIBLE,
            VerbClass::WriteIrreversible => CAP_WRITE_IRREVERSIBLE,
        }
        .to_string(),
    );
    for g in s.scope_gates {
        out.push(format!("gate::{g:?}"));
    }
    if s.blocked_from_freeform {
        out.push(CAP_BLOCKED_SENTINEL.into());
    }
    out
}

/// Caller delegation set — every capability the authority gate granted.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DelegationSet {
    pub granted: CapabilitySet,
}

impl DelegationSet {
    pub fn from_strings(entries: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            granted: entries.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum CompositionError {
    #[error("capability '{0}' required by plan but not delegated to caller")]
    CapabilityNotDelegated(String),
    #[error("plan contains a verb blocked from the freeform pipeline")]
    BlockedVerbInComposition,
}

/// Enforce: closure ⊆ delegated. The blocked sentinel is fatal regardless of
/// delegation — belt-and-braces.
pub fn enforce(
    intents: &[GoalSpec],
    delegation: &DelegationSet,
) -> Result<CapabilitySet, CompositionError> {
    let closure = capability_closure(intents);
    if closure.contains(CAP_BLOCKED_SENTINEL) {
        return Err(CompositionError::BlockedVerbInComposition);
    }
    for cap in &closure {
        if !delegation.granted.contains(cap) {
            return Err(CompositionError::CapabilityNotDelegated(cap.clone()));
        }
    }
    Ok(closure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::catalog_v1_hash;
    use std::collections::BTreeMap;

    fn spec(verb: VerbId) -> GoalSpec {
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
    fn closure_of_single_read_verb() {
        let closure = capability_closure(&[spec(VerbId::AuthorityResolve)]);
        assert!(closure.contains("urace-authority::op"));
        assert!(closure.contains(CAP_READ));
    }

    #[test]
    fn closure_of_mint_includes_write_and_gates() {
        let closure = capability_closure(&[spec(VerbId::LedgerTokenMint)]);
        assert!(closure.contains("urace-ledger::op"));
        assert!(closure.contains(CAP_WRITE_IRREVERSIBLE));
        assert!(closure.contains("gate::MintGate"));
        assert!(closure.contains("gate::D4"));
    }

    #[test]
    fn closure_of_two_intents_is_union() {
        let closure = capability_closure(&[
            spec(VerbId::AuthorityResolve),
            spec(VerbId::LedgerTokenMint),
        ]);
        assert!(closure.contains("urace-authority::op"));
        assert!(closure.contains("urace-ledger::op"));
        assert!(closure.contains(CAP_READ));
        assert!(closure.contains(CAP_WRITE_IRREVERSIBLE));
    }

    #[test]
    fn enforce_admits_subset_closure() {
        let plan = [spec(VerbId::AuthorityResolve)];
        let d = DelegationSet::from_strings([
            "urace-authority::op",
            CAP_READ,
            "something-extra",
        ]);
        let closure = enforce(&plan, &d).expect("ok");
        assert!(closure.is_subset(&d.granted));
    }

    #[test]
    fn enforce_rejects_missing_capability() {
        let plan = [spec(VerbId::LedgerTokenMint)];
        let d =
            DelegationSet::from_strings(["urace-ledger::op", CAP_WRITE_IRREVERSIBLE]);
        // Missing gate::MintGate + gate::D4
        let err = enforce(&plan, &d).unwrap_err();
        assert!(matches!(err, CompositionError::CapabilityNotDelegated(_)));
    }

    #[test]
    fn enforce_rejects_blocked_verb_even_with_wildcard() {
        let plan = [spec(VerbId::UpgradeActivateUpgrade)];
        // Even if the caller somehow has every capability, the blocked sentinel
        // trips first.
        let d = DelegationSet::from_strings([
            "urace-upgrade::op",
            CAP_WRITE_IRREVERSIBLE,
            CAP_BLOCKED_SENTINEL,
        ]);
        let err = enforce(&plan, &d).unwrap_err();
        assert_eq!(err, CompositionError::BlockedVerbInComposition);
    }

    #[test]
    fn enforce_is_monotonic_in_plan_size() {
        // Adding more intents only grows (or equals) the closure; it never shrinks.
        let one = capability_closure(&[spec(VerbId::AuthorityResolve)]);
        let two = capability_closure(&[
            spec(VerbId::AuthorityResolve),
            spec(VerbId::AuthorityResolveWithBudget),
        ]);
        assert!(one.is_subset(&two));
    }
}
