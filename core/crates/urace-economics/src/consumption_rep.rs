//! Consumption-side reputation ledger — surprise-weighted (A5).
//!
//! Earns reputation for *consuming* (borrowing, surfacing, validating) a feature.
//! Weight is `1 / (1 + consumers_before)`: the first consumer earns the full base
//! amount; late consumers earn a diminishing fraction. This incentivizes
//! surfacing novel high-quality features rather than crowding popular ones.
//!
//! Scope-partitioned: `(user_id, EconomyScope) → f64`. One ledger holds both
//! rails; dual-ledger isolation (F1/F4) reads only the matching-scope totals.

use std::collections::{HashMap, HashSet};

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use urace_types::EconomyScope;

/// Base reputation granted to the very first consumer. Later consumers earn
/// `BASE / (1 + consumers_before)`.
pub const CONSUMPTION_REP_BASE: f64 = 1.0;

#[derive(Debug, thiserror::Error)]
pub enum ConsumptionRepError {
    #[error("empty user_id")]
    EmptyUser,
    #[error("empty feature_id")]
    EmptyFeature,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct LedgerState {
    /// user_id → scope_tag → total rep. Nested maps keep JSON keys stringy.
    totals: HashMap<String, HashMap<String, f64>>,
    /// feature_id → set of users who already consumed it (for surprise weight).
    consumers: HashMap<String, HashSet<String>>,
}

/// Thread-safe scope-partitioned consumption-rep ledger.
#[derive(Debug, Default)]
pub struct ConsumptionRepLedger {
    inner: RwLock<LedgerState>,
}

impl ConsumptionRepLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a consumption event. Returns the rep delta credited.
    ///
    /// The surprise weight is based on the number of *distinct prior consumers*
    /// of this feature. Repeat consumption by the same user does not re-credit.
    pub fn record_consumption(
        &self,
        user_id: &str,
        feature_id: &str,
        scope: EconomyScope,
    ) -> Result<f64, ConsumptionRepError> {
        if user_id.is_empty() {
            return Err(ConsumptionRepError::EmptyUser);
        }
        if feature_id.is_empty() {
            return Err(ConsumptionRepError::EmptyFeature);
        }

        let mut state = self.inner.write();
        let entry = state.consumers.entry(feature_id.to_owned()).or_default();
        if !entry.insert(user_id.to_owned()) {
            // Already consumed by this user — no re-credit.
            return Ok(0.0);
        }
        let consumers_before = (entry.len() as u64).saturating_sub(1);
        let delta = CONSUMPTION_REP_BASE / (1.0 + consumers_before as f64);

        let user_row = state.totals.entry(user_id.to_owned()).or_default();
        *user_row.entry(scope.tag().to_owned()).or_insert(0.0) += delta;
        Ok(delta)
    }

    /// Total consumption rep for `(user, scope)`. Returns 0.0 for unknown keys.
    pub fn rep_for(&self, user_id: &str, scope: EconomyScope) -> f64 {
        self.inner
            .read()
            .totals
            .get(user_id)
            .and_then(|row| row.get(scope.tag()).copied())
            .unwrap_or(0.0)
    }

    /// Serializable snapshot of the full ledger state.
    pub fn snapshot(&self) -> impl Serialize {
        self.inner.read().clone()
    }

    /// Restore a ledger from a previously snapshotted state.
    pub fn restore(state_json: &str) -> Result<Self, serde_json::Error> {
        let state: LedgerState = serde_json::from_str(state_json)?;
        Ok(Self {
            inner: RwLock::new(state),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a5_first_consumer_earns_base() {
        let l = ConsumptionRepLedger::new();
        let d = l
            .record_consumption("alice", "feat-1", EconomyScope::Required)
            .unwrap();
        assert!((d - CONSUMPTION_REP_BASE).abs() < 1e-9);
        assert!((l.rep_for("alice", EconomyScope::Required) - CONSUMPTION_REP_BASE).abs() < 1e-9);
    }

    #[test]
    fn a5_later_consumers_earn_diminishing_rep() {
        let l = ConsumptionRepLedger::new();
        let d1 = l
            .record_consumption("alice", "f", EconomyScope::MetaOnly)
            .unwrap();
        let d2 = l
            .record_consumption("bob", "f", EconomyScope::MetaOnly)
            .unwrap();
        let d3 = l
            .record_consumption("carol", "f", EconomyScope::MetaOnly)
            .unwrap();
        assert!((d1 - 1.0).abs() < 1e-9);
        assert!((d2 - 0.5).abs() < 1e-9);
        assert!((d3 - (1.0 / 3.0)).abs() < 1e-9);
    }

    #[test]
    fn a5_repeat_consumption_no_recredit() {
        let l = ConsumptionRepLedger::new();
        let d1 = l
            .record_consumption("alice", "f", EconomyScope::Required)
            .unwrap();
        let d2 = l
            .record_consumption("alice", "f", EconomyScope::Required)
            .unwrap();
        assert!((d1 - 1.0).abs() < 1e-9);
        assert_eq!(d2, 0.0);
        assert!((l.rep_for("alice", EconomyScope::Required) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a5_scope_partitioned_totals() {
        let l = ConsumptionRepLedger::new();
        l.record_consumption("alice", "f-r", EconomyScope::Required)
            .unwrap();
        l.record_consumption("alice", "f-m", EconomyScope::MetaOnly)
            .unwrap();
        assert!((l.rep_for("alice", EconomyScope::Required) - 1.0).abs() < 1e-9);
        assert!((l.rep_for("alice", EconomyScope::MetaOnly) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a5_empty_inputs_rejected() {
        let l = ConsumptionRepLedger::new();
        assert!(matches!(
            l.record_consumption("", "f", EconomyScope::Required),
            Err(ConsumptionRepError::EmptyUser)
        ));
        assert!(matches!(
            l.record_consumption("u", "", EconomyScope::Required),
            Err(ConsumptionRepError::EmptyFeature)
        ));
    }

    #[test]
    fn a5_snapshot_restore_roundtrip() {
        let l = ConsumptionRepLedger::new();
        l.record_consumption("alice", "f", EconomyScope::Required)
            .unwrap();
        l.record_consumption("bob", "f", EconomyScope::Required)
            .unwrap();
        let s = serde_json::to_string(&l.snapshot()).unwrap();
        let restored = ConsumptionRepLedger::restore(&s).unwrap();
        assert!((restored.rep_for("alice", EconomyScope::Required) - 1.0).abs() < 1e-9);
        assert!((restored.rep_for("bob", EconomyScope::Required) - 0.5).abs() < 1e-9);
    }
}
