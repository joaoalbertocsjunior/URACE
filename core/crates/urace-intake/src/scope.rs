//! Phase 0d.8 — Scope resolution against the repo + crate graph.
//!
//! The `scope` field in a [`GoalSpec`] is user-controlled text. Without a
//! binding check, a prompt could say `scope="settlement"` while naming a
//! ledger-write verb, subverting the authority gate's scope-based policy.
//!
//! This module defines the canonical scope → owner-crate map and provides
//! `check_verb_in_scope`, which fails closed when the verb's owner crate
//! does not belong to the claimed scope.
//!
//! The scope catalog is fixed at compile time. Adding a scope or moving a
//! crate between scopes is a protocol-level change that must land alongside
//! the matching governance policy update.

use crate::goal_spec::GoalSpec;
use crate::verb_catalog::{spec as v1_spec, VerbId};
use std::collections::BTreeSet;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ScopeError {
    #[error("unknown scope '{0}' — not present in ScopeCatalog")]
    UnknownScope(String),
    #[error("verb's owner crate '{crate_name}' is not in scope '{scope}'")]
    VerbOutOfScope {
        scope: String,
        crate_name: &'static str,
    },
    #[error("scope cannot resolve an extension-verb without registry hint")]
    ExtensionWithoutRegistry,
}

/// One scope entry: name + the owner-crate set the scope admits.
pub struct ScopeEntry {
    pub name: &'static str,
    pub owner_crates: &'static [&'static str],
}

/// Fixed, compile-time scope catalog. Ordering is normative — reordering is a
/// protocol break.
pub const SCOPE_CATALOG: &[ScopeEntry] = &[
    ScopeEntry {
        name: "implementation",
        owner_crates: &[
            "urace-authority",
            "urace-executor",
            "urace-ledger",
            "urace-economics",
            "urace-exchange",
            "urace-work",
            "urace-adapters",
            "urace-upgrade",
        ],
    },
    ScopeEntry {
        name: "settlement",
        owner_crates: &["urace-settlement"],
    },
    ScopeEntry {
        name: "governance",
        owner_crates: &["urace-governance", "urace-authority"],
    },
    ScopeEntry {
        name: "network",
        owner_crates: &["urace-p2p"],
    },
    ScopeEntry {
        name: "web",
        owner_crates: &["urace-web"],
    },
    ScopeEntry {
        name: "assessment",
        owner_crates: &["urace-economics", "urace-ledger"],
    },
    ScopeEntry {
        name: "audit",
        owner_crates: &["urace-authority", "urace-ledger"],
    },
];

pub fn scope_entry(name: &str) -> Option<&'static ScopeEntry> {
    SCOPE_CATALOG.iter().find(|e| e.name == name)
}

/// Enumerate the valid scope names for diagnostics / fuzzing.
pub fn known_scopes() -> BTreeSet<&'static str> {
    SCOPE_CATALOG.iter().map(|e| e.name).collect()
}

/// Fail-closed: the verb's owner crate must be in the scope's crate set.
pub fn check_verb_in_scope(verb: VerbId, scope: &str) -> Result<(), ScopeError> {
    let entry = scope_entry(scope).ok_or_else(|| ScopeError::UnknownScope(scope.into()))?;
    match v1_spec(verb) {
        Some(s) => {
            if entry.owner_crates.contains(&s.owner_crate) {
                Ok(())
            } else {
                Err(ScopeError::VerbOutOfScope {
                    scope: scope.into(),
                    crate_name: s.owner_crate,
                })
            }
        }
        None => Err(ScopeError::ExtensionWithoutRegistry),
    }
}

/// Apply [`check_verb_in_scope`] over every candidate in an intent plan.
pub fn check_plan_scopes(intents: &[GoalSpec]) -> Result<(), ScopeError> {
    for g in intents {
        check_verb_in_scope(g.verb, &g.scope)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::catalog_v1_hash;
    use std::collections::BTreeMap;

    fn spec(verb: VerbId, scope: &str) -> GoalSpec {
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: scope.into(),
            title: "t".into(),
            reason: None,
            args: BTreeMap::new(),
            confirm_token: Some("tok".into()),
            nonce: hex::encode([1u8; 16]),
            epoch: 0,
        }
    }

    #[test]
    fn mint_admits_implementation_scope() {
        check_verb_in_scope(VerbId::LedgerTokenMint, "implementation")
            .expect("mint is in implementation scope");
    }

    #[test]
    fn mint_rejects_settlement_scope() {
        let err = check_verb_in_scope(VerbId::LedgerTokenMint, "settlement").unwrap_err();
        assert!(matches!(err, ScopeError::VerbOutOfScope { .. }));
    }

    #[test]
    fn settlement_verb_admits_settlement_scope() {
        check_verb_in_scope(VerbId::SettlementWithdrawToEvm, "settlement").expect("ok");
    }

    #[test]
    fn unknown_scope_rejected() {
        let err = check_verb_in_scope(VerbId::LedgerTokenMint, "nonsense").unwrap_err();
        assert_eq!(err, ScopeError::UnknownScope("nonsense".into()));
    }

    #[test]
    fn plan_rejects_mixed_scopes_with_mismatch() {
        let err = check_plan_scopes(&[
            spec(VerbId::LedgerTokenMint, "implementation"),
            spec(VerbId::SettlementWithdrawToEvm, "implementation"),
        ])
        .unwrap_err();
        // Settlement verb is NOT in implementation scope.
        assert!(matches!(err, ScopeError::VerbOutOfScope { .. }));
    }

    #[test]
    fn plan_admits_consistent_scopes() {
        check_plan_scopes(&[
            spec(VerbId::LedgerTokenMint, "implementation"),
            spec(VerbId::AuthorityResolve, "implementation"),
        ])
        .expect("ok");
    }

    #[test]
    fn known_scopes_matches_catalog() {
        let s = known_scopes();
        assert!(s.contains("implementation"));
        assert!(s.contains("settlement"));
        assert!(s.contains("governance"));
        assert_eq!(s.len(), SCOPE_CATALOG.len());
    }

    #[test]
    fn extension_without_registry_errors() {
        let err = check_verb_in_scope(VerbId::Extension(0), "implementation").unwrap_err();
        assert_eq!(err, ScopeError::ExtensionWithoutRegistry);
    }
}
