//! G5 — Cross-rail separation of duties.
//!
//! Baseline `duties::check_contributor_not_verifier` catches the single-rail
//! case (alice contributes AND verifies the same claim). G5 closes the
//! cross-rail cousin: alice contributes on MetaOnly then "returns" as a
//! verifier for the same `feature_hash` on Required (or vice versa), either
//! directly or via a second identity she controls.
//!
//! The ledger records every (actor, feature_hash, role, scope) tuple. A
//! subsequent attempt by the same actor to play the opposite role on the same
//! feature is refused — regardless of which rail the first role lived on.
//!
//! Pure policy: the caller persists the ledger; this module only decides.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_types::EconomyScope;

/// The two roles G5 tracks across rails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DutyRole {
    Contributor,
    Verifier,
}

/// One recorded role-performance for a feature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolePerformance {
    pub actor_id: String,
    pub feature_hash: String,
    pub role: DutyRole,
    pub scope: EconomyScope,
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum CrossRailDutiesError {
    #[error("actor {actor} already played {prior_role:?} on feature {feature} on rail {prior_scope:?}; cannot now play {attempted_role:?} on rail {attempted_scope:?}")]
    CrossRoleReuse {
        actor: String,
        feature: String,
        prior_role: DutyRole,
        prior_scope: EconomyScope,
        attempted_role: DutyRole,
        attempted_scope: EconomyScope,
    },
    #[error("empty actor or feature identifier")]
    EmptyIdentifier,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossRailDutiesLedger {
    /// `(actor_id, feature_hash) → (role, scope)` of the *first* role recorded.
    /// Second call with the opposite role is rejected.
    #[serde(with = "history_serde")]
    history: BTreeMap<(String, String), (DutyRole, EconomyScope)>,
}

mod history_serde {
    use super::{DutyRole, EconomyScope};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;

    #[derive(Serialize, Deserialize)]
    struct Entry {
        actor: String,
        feature: String,
        role: DutyRole,
        scope: EconomyScope,
    }

    pub fn serialize<S: Serializer>(
        map: &BTreeMap<(String, String), (DutyRole, EconomyScope)>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let v: Vec<Entry> = map
            .iter()
            .map(|((a, f), (r, sc))| Entry {
                actor: a.clone(),
                feature: f.clone(),
                role: *r,
                scope: *sc,
            })
            .collect();
        v.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<BTreeMap<(String, String), (DutyRole, EconomyScope)>, D::Error> {
        let v: Vec<Entry> = Vec::deserialize(d)?;
        Ok(v.into_iter()
            .map(|e| ((e.actor, e.feature), (e.role, e.scope)))
            .collect())
    }
}

impl CrossRailDutiesLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Attempt to record `performance`. Returns `Ok(())` if either (a) this
    /// actor has never touched this feature, or (b) the actor is repeating
    /// the *same* role (idempotent re-record on retry). Returns an error
    /// when the actor attempts the opposite role on the same feature,
    /// regardless of rail.
    pub fn record(&mut self, p: &RolePerformance) -> Result<(), CrossRailDutiesError> {
        if p.actor_id.is_empty() || p.feature_hash.is_empty() {
            return Err(CrossRailDutiesError::EmptyIdentifier);
        }
        let key = (p.actor_id.clone(), p.feature_hash.clone());
        if let Some((prior_role, prior_scope)) = self.history.get(&key) {
            if *prior_role != p.role {
                return Err(CrossRailDutiesError::CrossRoleReuse {
                    actor: p.actor_id.clone(),
                    feature: p.feature_hash.clone(),
                    prior_role: *prior_role,
                    prior_scope: *prior_scope,
                    attempted_role: p.role,
                    attempted_scope: p.scope,
                });
            }
            return Ok(());
        }
        self.history.insert(key, (p.role, p.scope));
        Ok(())
    }

    /// Read-only lookup — what role (if any) did `actor` play on `feature`?
    pub fn prior_role(&self, actor: &str, feature: &str) -> Option<(DutyRole, EconomyScope)> {
        self.history
            .get(&(actor.to_owned(), feature.to_owned()))
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perf(a: &str, f: &str, r: DutyRole, s: EconomyScope) -> RolePerformance {
        RolePerformance {
            actor_id: a.into(),
            feature_hash: f.into(),
            role: r,
            scope: s,
        }
    }

    #[test]
    fn g5_fresh_contributor_recorded() {
        let mut l = CrossRailDutiesLedger::new();
        assert!(l
            .record(&perf(
                "alice",
                "F1",
                DutyRole::Contributor,
                EconomyScope::Required
            ))
            .is_ok());
    }

    #[test]
    fn g5_same_role_idempotent() {
        let mut l = CrossRailDutiesLedger::new();
        l.record(&perf(
            "alice",
            "F1",
            DutyRole::Contributor,
            EconomyScope::Required,
        ))
        .unwrap();
        // Repeat contributor on same feature → ok, no error.
        assert!(l
            .record(&perf(
                "alice",
                "F1",
                DutyRole::Contributor,
                EconomyScope::Required
            ))
            .is_ok());
    }

    #[test]
    fn g5_contributor_then_verifier_same_rail_rejected() {
        let mut l = CrossRailDutiesLedger::new();
        l.record(&perf(
            "alice",
            "F1",
            DutyRole::Contributor,
            EconomyScope::Required,
        ))
        .unwrap();
        assert!(matches!(
            l.record(&perf(
                "alice",
                "F1",
                DutyRole::Verifier,
                EconomyScope::Required
            )),
            Err(CrossRailDutiesError::CrossRoleReuse { .. })
        ));
    }

    #[test]
    fn g5_contributor_meta_then_verifier_required_rejected() {
        // The whole point of G5: cross-rail laundering of role.
        let mut l = CrossRailDutiesLedger::new();
        l.record(&perf(
            "alice",
            "F1",
            DutyRole::Contributor,
            EconomyScope::MetaOnly,
        ))
        .unwrap();
        let err = l.record(&perf(
            "alice",
            "F1",
            DutyRole::Verifier,
            EconomyScope::Required,
        ));
        assert!(matches!(
            err,
            Err(CrossRailDutiesError::CrossRoleReuse { .. })
        ));
    }

    #[test]
    fn g5_verifier_required_then_contributor_meta_rejected() {
        let mut l = CrossRailDutiesLedger::new();
        l.record(&perf(
            "alice",
            "F1",
            DutyRole::Verifier,
            EconomyScope::Required,
        ))
        .unwrap();
        let err = l.record(&perf(
            "alice",
            "F1",
            DutyRole::Contributor,
            EconomyScope::MetaOnly,
        ));
        assert!(matches!(
            err,
            Err(CrossRailDutiesError::CrossRoleReuse { .. })
        ));
    }

    #[test]
    fn g5_different_features_independent() {
        let mut l = CrossRailDutiesLedger::new();
        l.record(&perf(
            "alice",
            "F1",
            DutyRole::Contributor,
            EconomyScope::Required,
        ))
        .unwrap();
        // alice may verify a different feature.
        assert!(l
            .record(&perf(
                "alice",
                "F2",
                DutyRole::Verifier,
                EconomyScope::Required
            ))
            .is_ok());
    }

    #[test]
    fn g5_different_actors_independent() {
        let mut l = CrossRailDutiesLedger::new();
        l.record(&perf(
            "alice",
            "F1",
            DutyRole::Contributor,
            EconomyScope::MetaOnly,
        ))
        .unwrap();
        // bob may verify the feature alice contributed to.
        assert!(l
            .record(&perf(
                "bob",
                "F1",
                DutyRole::Verifier,
                EconomyScope::Required
            ))
            .is_ok());
    }

    #[test]
    fn g5_empty_identifier_rejected() {
        let mut l = CrossRailDutiesLedger::new();
        assert!(matches!(
            l.record(&perf(
                "",
                "F1",
                DutyRole::Contributor,
                EconomyScope::Required
            )),
            Err(CrossRailDutiesError::EmptyIdentifier)
        ));
        assert!(matches!(
            l.record(&perf(
                "alice",
                "",
                DutyRole::Verifier,
                EconomyScope::Required
            )),
            Err(CrossRailDutiesError::EmptyIdentifier)
        ));
    }

    #[test]
    fn g5_prior_role_lookup() {
        let mut l = CrossRailDutiesLedger::new();
        assert_eq!(l.prior_role("alice", "F1"), None);
        l.record(&perf(
            "alice",
            "F1",
            DutyRole::Contributor,
            EconomyScope::MetaOnly,
        ))
        .unwrap();
        assert_eq!(
            l.prior_role("alice", "F1"),
            Some((DutyRole::Contributor, EconomyScope::MetaOnly))
        );
    }

    #[test]
    fn g5_error_payload_preserves_scopes() {
        let mut l = CrossRailDutiesLedger::new();
        l.record(&perf(
            "alice",
            "F1",
            DutyRole::Contributor,
            EconomyScope::MetaOnly,
        ))
        .unwrap();
        let err = l
            .record(&perf(
                "alice",
                "F1",
                DutyRole::Verifier,
                EconomyScope::Required,
            ))
            .unwrap_err();
        match err {
            CrossRailDutiesError::CrossRoleReuse {
                prior_role,
                prior_scope,
                attempted_role,
                attempted_scope,
                ..
            } => {
                assert_eq!(prior_role, DutyRole::Contributor);
                assert_eq!(prior_scope, EconomyScope::MetaOnly);
                assert_eq!(attempted_role, DutyRole::Verifier);
                assert_eq!(attempted_scope, EconomyScope::Required);
            }
            _ => panic!("expected CrossRoleReuse"),
        }
    }

    #[test]
    fn g5_serde_roundtrip_preserves_history() {
        let mut l = CrossRailDutiesLedger::new();
        l.record(&perf(
            "alice",
            "F1",
            DutyRole::Contributor,
            EconomyScope::MetaOnly,
        ))
        .unwrap();
        let json = serde_json::to_string(&l).unwrap();
        let back: CrossRailDutiesLedger = serde_json::from_str(&json).unwrap();
        // Cross-role attempt on restored ledger still rejected.
        let mut back = back;
        assert!(matches!(
            back.record(&perf(
                "alice",
                "F1",
                DutyRole::Verifier,
                EconomyScope::Required
            )),
            Err(CrossRailDutiesError::CrossRoleReuse { .. })
        ));
    }
}
