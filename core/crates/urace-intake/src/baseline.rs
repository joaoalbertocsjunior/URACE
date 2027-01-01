//! Phase 0d.12 — Baseline binding + catalog version pinning + TTL.
//!
//! A freeform prompt is parsed at a point in time against a specific
//! `verb_catalog` revision and `GoalSpec` schema version. The parsed
//! [`GoalSpec`] carries `catalog_hash` and `goal_spec_version` fields — but on
//! its own that is not enough: an attacker could delay dispatch of an old
//! parse past a catalog extension or a schema bump, and slip through verbs
//! that were briefly unguarded.
//!
//! This module adds three fail-closed checks around the parse artifact:
//!
//! 1. **Catalog pin** — the goal's `catalog_hash` must match the runtime's
//!    current catalog digest (post-extension registrations are reflected
//!    through the checker's `expected_catalog_hash`).
//! 2. **Schema pin** — `goal_spec_version` must match the runtime's currently
//!    accepted version. A node that upgrades the schema stops honoring old
//!    parses explicitly.
//! 3. **TTL** — the parse carries an `issued_at_epoch` + `ttl_epochs`; the
//!    checker rejects parses older than TTL or future-dated (clock skew).

use crate::goal_spec::GoalSpec;

/// Baseline metadata carried alongside a parsed GoalSpec. Separate from the
/// GoalSpec itself so that an auditor can see parse-time facts the signer
/// may not have controlled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Baseline {
    pub catalog_hash: String,
    pub goal_spec_version: u32,
    pub issued_at_epoch: u64,
    pub ttl_epochs: u64,
}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum BaselineError {
    #[error("catalog hash mismatch: expected={expected} actual={actual}")]
    CatalogHashMismatch { expected: String, actual: String },
    #[error("GoalSpec version mismatch: expected={expected} actual={actual}")]
    UnsupportedGoalSpecVersion { expected: u32, actual: u32 },
    #[error("baseline issued in the future: issued_at={issued_at} current={current}")]
    IssuedInFuture { issued_at: u64, current: u64 },
    #[error("baseline expired: issued_at={issued_at} ttl={ttl} current={current}")]
    Expired {
        issued_at: u64,
        ttl: u64,
        current: u64,
    },
    #[error("TTL {ttl} exceeds hard max {max}")]
    TtlTooLarge { ttl: u64, max: u64 },
}

/// Hard upper bound on TTL — keeps parses from lingering unboundedly.
/// 10 epochs matches the edge-defense dedup horizon + enough buffer for
/// retries without creating an open window for stale admissions.
pub const MAX_TTL_EPOCHS: u64 = 10;

#[derive(Debug, Clone)]
pub struct BaselineChecker {
    expected_catalog_hash: String,
    expected_goal_spec_version: u32,
    current_epoch: u64,
}

impl BaselineChecker {
    pub fn new(
        expected_catalog_hash: impl Into<String>,
        expected_goal_spec_version: u32,
        current_epoch: u64,
    ) -> Self {
        Self {
            expected_catalog_hash: expected_catalog_hash.into(),
            expected_goal_spec_version,
            current_epoch,
        }
    }

    pub fn advance_epoch(&mut self, new_epoch: u64) {
        if new_epoch > self.current_epoch {
            self.current_epoch = new_epoch;
        }
    }

    pub fn rotate_catalog(&mut self, new_hash: impl Into<String>) {
        self.expected_catalog_hash = new_hash.into();
    }

    pub fn current_epoch(&self) -> u64 {
        self.current_epoch
    }

    pub fn expected_catalog_hash(&self) -> &str {
        &self.expected_catalog_hash
    }

    /// Validate an explicit Baseline envelope.
    pub fn check(&self, b: &Baseline) -> Result<(), BaselineError> {
        if b.ttl_epochs > MAX_TTL_EPOCHS {
            return Err(BaselineError::TtlTooLarge {
                ttl: b.ttl_epochs,
                max: MAX_TTL_EPOCHS,
            });
        }
        if b.catalog_hash != self.expected_catalog_hash {
            return Err(BaselineError::CatalogHashMismatch {
                expected: self.expected_catalog_hash.clone(),
                actual: b.catalog_hash.clone(),
            });
        }
        if b.goal_spec_version != self.expected_goal_spec_version {
            return Err(BaselineError::UnsupportedGoalSpecVersion {
                expected: self.expected_goal_spec_version,
                actual: b.goal_spec_version,
            });
        }
        if b.issued_at_epoch > self.current_epoch {
            return Err(BaselineError::IssuedInFuture {
                issued_at: b.issued_at_epoch,
                current: self.current_epoch,
            });
        }
        let age = self.current_epoch.saturating_sub(b.issued_at_epoch);
        if age > b.ttl_epochs {
            return Err(BaselineError::Expired {
                issued_at: b.issued_at_epoch,
                ttl: b.ttl_epochs,
                current: self.current_epoch,
            });
        }
        Ok(())
    }

    /// Convenience: check a GoalSpec + externally-supplied issue metadata.
    pub fn check_goal(
        &self,
        goal: &GoalSpec,
        issued_at_epoch: u64,
        ttl_epochs: u64,
    ) -> Result<(), BaselineError> {
        self.check(&Baseline {
            catalog_hash: goal.catalog_hash.clone(),
            goal_spec_version: goal.goal_spec_version,
            issued_at_epoch,
            ttl_epochs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::{catalog_v1_hash, VerbId};
    use std::collections::BTreeMap;

    fn goal() -> GoalSpec {
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb: VerbId::AuthorityResolve,
            scope: "implementation".into(),
            title: "t".into(),
            reason: None,
            args: BTreeMap::new(),
            confirm_token: Some("tok".into()),
            nonce: hex::encode([1u8; 16]),
            epoch: 0,
        }
    }

    fn checker() -> BaselineChecker {
        BaselineChecker::new(hex::encode(catalog_v1_hash()), GOAL_SPEC_VERSION, 100)
    }

    #[test]
    fn admits_fresh_in_window_baseline() {
        let c = checker();
        c.check_goal(&goal(), 95, 10).expect("ok, age=5, ttl=10");
    }

    #[test]
    fn rejects_catalog_hash_mismatch() {
        let c = checker();
        let mut g = goal();
        g.catalog_hash = hex::encode([0u8; 32]);
        let err = c.check_goal(&g, 99, 5).unwrap_err();
        assert!(matches!(err, BaselineError::CatalogHashMismatch { .. }));
    }

    #[test]
    fn rejects_goal_spec_version_mismatch() {
        let c = checker();
        let mut g = goal();
        g.goal_spec_version = GOAL_SPEC_VERSION + 1;
        let err = c.check_goal(&g, 99, 5).unwrap_err();
        assert!(matches!(
            err,
            BaselineError::UnsupportedGoalSpecVersion { .. }
        ));
    }

    #[test]
    fn rejects_issued_in_future() {
        let c = checker();
        let err = c.check_goal(&goal(), 101, 5).unwrap_err();
        assert_eq!(
            err,
            BaselineError::IssuedInFuture {
                issued_at: 101,
                current: 100,
            }
        );
    }

    #[test]
    fn rejects_expired_past_ttl() {
        let c = checker();
        // age = 100 - 80 = 20, ttl = 5 → expired.
        let err = c.check_goal(&goal(), 80, 5).unwrap_err();
        assert!(matches!(err, BaselineError::Expired { .. }));
    }

    #[test]
    fn rejects_ttl_over_hard_max() {
        let c = checker();
        let err = c.check_goal(&goal(), 100, MAX_TTL_EPOCHS + 1).unwrap_err();
        assert!(matches!(err, BaselineError::TtlTooLarge { .. }));
    }

    #[test]
    fn rotate_catalog_invalidates_old_hashes() {
        let mut c = checker();
        c.rotate_catalog(hex::encode([9u8; 32]));
        // The goal was pinned to v1 hash; after rotation it fails.
        let err = c.check_goal(&goal(), 100, 5).unwrap_err();
        assert!(matches!(err, BaselineError::CatalogHashMismatch { .. }));
    }

    #[test]
    fn advance_epoch_is_monotonic() {
        let mut c = checker();
        assert_eq!(c.current_epoch(), 100);
        c.advance_epoch(50); // ignored
        assert_eq!(c.current_epoch(), 100);
        c.advance_epoch(150);
        assert_eq!(c.current_epoch(), 150);
    }

    #[test]
    fn edge_case_age_equals_ttl_admits() {
        let c = checker();
        // age = 100 - 95 = 5 == ttl=5 → still admissible (inclusive boundary).
        c.check_goal(&goal(), 95, 5).expect("boundary admitted");
    }
}
